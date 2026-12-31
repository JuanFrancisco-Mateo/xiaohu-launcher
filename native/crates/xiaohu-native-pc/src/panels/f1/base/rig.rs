//! Settings picked from the PC (Xiaohu Native's auto-detect, from its `rig.rs`): what the card, memory
//! and monitor are ([`detect_in_game`]), the tier that follows from the card's video memory budget
//! and the caps on it, and the F1 preset and rows that tier starts from ([`recommend`]), each
//! choice with its reason. The decisions are Xiaohu Native's, made in Xiaohu Native's own rows
//! (`XIAOHU_NATIVE_MENU_CONSOLE`, `XIAOHU_NATIVE_MENU_DLSS`, ...); [`base_picks`] puts them onto the rows this
//! build has (the console, the output size, the upscaler's mode, frame generation, texture
//! detail), and the menu (`crate::panels::f1`) writes those.
//!
//! The picks are only a base: written once ([`to_write`] with [`Fill::Unset`], at the first start)
//! with a mark of what was written ([`AUTO_KEY`]), after which every row is the player's and
//! nothing re-applies them; F1's "AUTO-DETECT: RUN AGAIN" ([`Fill::All`]) replaces them and names
//! each change ([`changes`]), with UNDO. [`origin`] tells which rows are still auto and which the
//! player changed.
//!
//! The decisions are plain functions of a [`Hardware`], so they are tested with made-up PCs.
//!
//! Tiers, by the DXGI local budget (what Windows lets the game use, about 93 % of the card's
//! own memory; an "8 GB" card shows 7.2-7.5 GB, so the cut-offs sit below the sizes cards
//! are sold by):
//!
//! | Tier | Budget | Starts from | Basis |
//! |---|---|---|---|
//! | 0 | under 6.3 GB | ULTRA PERFORMANCE rows at 960x540, DLSS Performance; a 6 GB card with textures one level down, as the launcher starts it | reckoned (`fits.rs`: about 4.5 GB of the 5.1 to 5.3 a 6 GB card leaves), not measured |
//! | 1 | 6.3 to 9 GB | LOW (Series S, 1120x624, DLSS Balanced), an RTX card with full textures: as the launcher starts it | reckoned (about 5.2 GB of 7.0 to 7.3) from runs on an RTX 4070, one of them held to 8 GB |
//! | 2 | 9 to 14 GB | RTX: Series X at the monitor's size, 2560x1440 with DLSS Balanced at the most, slower ones 1920x1080 ([`fast_for_tier_2`]); Radeon and Arc by their [`pace`] | measured on an RTX 4070 12 GB and in the records of three Radeons, the others reckoned from them |
//! | 3 | 14 to 20 GB | Series X: 2560x1440 with DLSS Quality, on a 4K monitor 3840x2160 with Performance, on one of 1080 lines all of its pixels; an RTX 4060 Ti or 5060 Ti 1920x1080 with Quality | reckoned from one RTX 5080's logs and an RTX 4070 |
//! | 4 | 20 GB and more | MAX rows, 4K only on a 4K monitor and with DLSS Quality there | a guess (four player reports) |
//!
//! Tier 2 alone rests on runs of ours on such a card, an RTX 4070 (tier 1 once did: one RTX 2070 SUPER with a much older engine). "Player reports" are fps numbers players posted
//! on the project's chat server in December 2026 (their claims; no logs read), not measurements.
//!
//! Caps on the tier (player reports, Dec 2026): 16 GB of memory or less -> at most tier 1
//! (those PCs sat near 10 fps and crashed in the city, whatever the card), with 1280x720 drawn on a larger card; RTX 20/30 and cards
//! without DLSS -> at most tier 2 (fps follows the generation more than the memory: a 24 GB
//! RTX 3090 ran like an 8 GB card); a laptop card -> at most tier 1, but an RTX one of
//! 12 GB or more is a slower card of tier 2.
//!
//! After the tier: a card with no upscaler of its maker's (a GTX), and one of AMD's or Intel's
//! under 9 GB, plays Series S at 1280x720 with a 1920x1080 picture. AMD's and Intel's of tier 2
//! have FSR for the larger pictures, their size goes by how fast they are ([`pace`]), and their
//! textures are whole from a budget of 10.5 GB on.
//! Ray tracing has no row in the picks: where nobody chose, the card decides (`settings::classic`:
//! on with an RTX 50 of 12 GB or more, off with every other card), and the reasons say so.
//! DLSS frame generation 2x only on an RTX 40 or later with GPU scheduling on,
//! tier 2 or more (under 9 GB its room starves the textures) and a screen of 85 Hz or more
//! (`FG_LEAST_HZ`); RTX 20/30 leave it off (FSR 3 stays an opt-in in F1). The frame cap is none
//! of the picks: it goes by the screen (`settings::by_screen`, 30 to 60 frames of the game's own).
//!
//! Left out of Xiaohu Native's: the Resizable BAR check through the Vulkan loader (it changes no pick,
//! only a note, and loads Vulkan's layers into the process), so [`Hardware::rebar`] stays unknown.

/// Xiaohu Native's F1 presets ("PRESETS" row, its `host/menu.rs`), which the tiers start from.
mod settings {
    pub const PRESET: &str = "XIAOHU_NATIVE_MENU_PRESET";
    const X_RES: &str = "XIAOHU_NATIVE_MENU_RES";
    const S_RES: &str = "XIAOHU_NATIVE_MENU_S_RES";
    const DLSS: &str = "XIAOHU_NATIVE_MENU_DLSS";
    const RT: &str = "XIAOHU_NATIVE_MENU_RT";
    #[rustfmt::skip]
    const PRESETS: &[(&str, &[(&str, &str)])] = &[
        ("ultra", &[("XIAOHU_NATIVE_MENU_CONSOLE", "series-s"), (S_RES, "540"), (X_RES, "1080to1440"), (DLSS, "performance"), (RT, "off"),
            ("XIAOHU_NATIVE_AMBIENT", ""), ("XIAOHU_NATIVE_AMBIENT_SPECULAR", ""), ("XIAOHU_NATIVE_AMBIENT_AIR", ""), ("XIAOHU_NATIVE_PAINTED_EVERY", ""), ("XIAOHU_NATIVE_TEXTURE_QUALITY", "low")]),
        ("low", &[("XIAOHU_NATIVE_MENU_CONSOLE", "series-s"), (S_RES, "626"), (X_RES, "1080to1440"), (DLSS, "balanced"), (RT, "off"),
            ("XIAOHU_NATIVE_AMBIENT", "0.8"), ("XIAOHU_NATIVE_AMBIENT_SPECULAR", "1"), ("XIAOHU_NATIVE_AMBIENT_AIR", "1"), ("XIAOHU_NATIVE_PAINTED_EVERY", ""), ("XIAOHU_NATIVE_TEXTURE_QUALITY", "half")]),
        ("medium", &[("XIAOHU_NATIVE_MENU_CONSOLE", "series-s"), (S_RES, "720"), (X_RES, "1080to1440"), (DLSS, "quality"), (RT, "off"),
            ("XIAOHU_NATIVE_AMBIENT", "0.8"), ("XIAOHU_NATIVE_AMBIENT_SPECULAR", "1"), ("XIAOHU_NATIVE_AMBIENT_AIR", "1"), ("XIAOHU_NATIVE_PAINTED_EVERY", ""), ("XIAOHU_NATIVE_TEXTURE_QUALITY", "half")]),
        ("high", &[("XIAOHU_NATIVE_MENU_CONSOLE", "series-x"), (X_RES, "1080to1440"), (S_RES, "720"), (DLSS, "quality"), (RT, "off"),
            ("XIAOHU_NATIVE_AMBIENT", "0.8"), ("XIAOHU_NATIVE_AMBIENT_SPECULAR", "1"), ("XIAOHU_NATIVE_AMBIENT_AIR", "1"), ("XIAOHU_NATIVE_PAINTED_EVERY", ""), ("XIAOHU_NATIVE_TEXTURE_QUALITY", "medium")]),
        ("veryhigh", &[("XIAOHU_NATIVE_MENU_CONSOLE", "series-x"), (X_RES, "1440"), (S_RES, "720"), (DLSS, "dlaa"), (RT, "software"),
            ("XIAOHU_NATIVE_AMBIENT", "0.8"), ("XIAOHU_NATIVE_AMBIENT_SPECULAR", "1"), ("XIAOHU_NATIVE_AMBIENT_AIR", "1"), ("XIAOHU_NATIVE_PAINTED_EVERY", ""), ("XIAOHU_NATIVE_TEXTURE_QUALITY", "")]),
        ("max", &[("XIAOHU_NATIVE_MENU_CONSOLE", "series-x"), (X_RES, "4k"), (S_RES, "720"), (DLSS, "dlaa"), (RT, "hardware"),
            ("XIAOHU_NATIVE_AMBIENT", "0.8"), ("XIAOHU_NATIVE_AMBIENT_SPECULAR", "1"), ("XIAOHU_NATIVE_AMBIENT_AIR", "1"), ("XIAOHU_NATIVE_PAINTED_EVERY", "4"), ("XIAOHU_NATIVE_TEXTURE_QUALITY", "")]),
    ];

    /// The rows preset `name` sets; `None` for `custom` or an unknown name.
    pub fn preset_rows(name: &str) -> Option<&'static [(&'static str, &'static str)]> {
        PRESETS.iter().find(|(n, _)| *n == name).map(|(_, rows)| *rows)
    }
}

/// An NVIDIA RTX card's generation (20, 30, 40, 50) and whether it is a workstation card, from
/// its name (Xiaohu Native's `streamline::rtx_generation`).
pub fn rtx_generation(name: &str) -> Option<(u32, bool)> {
    let name = letters_and_digits(name);
    let words: Vec<&str> = name.split_whitespace().collect();
    let at = words.iter().position(|w| w.starts_with("RTX"))?;
    let has = |w: &str| words.contains(&w);
    if has("BLACKWELL") || words.get(at + 1) == Some(&"PRO") {
        return Some((50, true));
    }
    if has("ADA") {
        return Some((40, true));
    }
    if let Some(next) = words.get(at + 1)
        && let Some(digits) = next.strip_prefix('A')
        && digits.starts_with(|c: char| c.is_ascii_digit())
    {
        return Some((30, true));
    }
    let model = rtx_model(&name)?;
    if has("QUADRO") {
        return Some((20, true));
    }
    Some((model / 100, false))
}

/// A card name's ASCII letters (upper case) and digits, anything else a space.
pub(super) fn letters_and_digits(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { ' ' }).collect()
}

/// The model number of a GeForce RTX card in its name: the four digits after "RTX" (4080 in
/// "NVIDIA GeForce RTX 4080 SUPER"); `None` for another name.
pub(super) fn rtx_model(name: &str) -> Option<u32> {
    let name = letters_and_digits(name);
    let at = name.find("RTX")?;
    let mut rest = name[at + 3..].trim_start();
    // "RTX(TM) 5080", "RTX(R) 5080": the mark's letters come before the number.
    for mark in ["TM ", "R "] {
        if let Some(after) = rest.strip_prefix(mark) {
            rest = after.trim_start();
        }
    }
    let model: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if model.len() == 4 { model.parse().ok() } else { None }
}

/// How large a picture a Radeon or an Arc with 10 GB or more draws well, without rays.
///
/// From players' records of 29 Dec 2026, in the world with rays off: an RX 9070 XT took 13.2 ms a frame (the middle of 15 looks) at 1120x624 drawn, an
/// RX 6950 XT 17.4 ms (144 looks) at 1280x720, and an RX 9060 XT 29.9 ms (102 looks) at 2560x1440, with 21.5 ms of its card in the one look at 1704x960.
/// The other cards are reckoned from these three by what they do in other games: no RX 7000 and no Arc has sent a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pace {
    /// 2560x1440 with Quality (1704x960 drawn): about 17 ms on an RX 9070 XT.
    Fast,
    /// 2560x1440 with Balanced (1485x835): about 19 to 22 ms.
    Middle,
    /// 1920x1080 with Quality (1280x720): about 20 ms on an RX 9060 XT.
    Slow,
}

/// By the card's name; one that is not known here is a slow one.
fn pace(name: &str) -> Pace {
    let name = letters_and_digits(name);
    let words: Vec<&str> = name.split_whitespace().collect();
    let Some(model) = words.iter().position(|w| *w == "RX").and_then(|at| words.get(at + 1)) else { return Pace::Slow };
    match *model {
        "9070" | "7900" => Pace::Fast,
        "6900" | "6950" | "7800" => Pace::Middle,
        "6800" if words.contains(&"XT") => Pace::Middle,
        _ => Pace::Slow,
    }
}

/// The same for "60 fps". None: no RX 6000, 7000 or 9000.
pub(super) fn radeon_pace(name: &str) -> Option<Pace> {
    let letters = letters_and_digits(name);
    let model = letters.split_whitespace().skip_while(|w| *w != "RX").nth(1)?.trim_end_matches(['M', 'S']);
    let of_these = model.len() == 4 && model.bytes().all(|b| b.is_ascii_digit()) && model.starts_with(['6', '7', '9']);
    of_these.then(|| pace(name))
}

/// How many pixels of the world a PS5 Pro draws: 2560x1440, enlarged to 3840x2160 (reports of Digital Foundry's analysis, November 2026; not measured by
/// us). A little more, for the rounding of 4K with Quality.
const OF_A_PRO: f64 = 3.7e6;
/// 4K with Balanced is 2.79 million.
const NEAR_A_PRO: f64 = 2.8e6;
/// 2560x1440 with Quality is 1.64 million.
const FAR_FROM_A_PRO: f64 = 1.7e6;

/// For the preset "Like a PS5 Pro": the most pixels of the world a card is to draw, so that more than 30 frames a second are left and its memory is not
/// full. An RTX 5080 took 29 ms for 3.7 million with Ray Reconstruction, and its 16 GB were full (28 Dec 2026): so many are for the two largest cards. An
/// RTX 5070 took 20 to 24 ms for 1.6 million, and its 12 GB were nearly full. The rest is reckoned: the preset itself has been measured on no card.
pub(in crate::panels::f1) fn pixels_like_a_pro(card: &str, memory: u64) -> f64 {
    // (Cards of 20 and 16 GB show a little less.)
    const CARD_16_GB: u64 = 15 << 30;
    const CARD_20_GB: u64 = 19 << 30;
    let large = memory >= CARD_16_GB;
    if radeon_pace(card) == Some(Pace::Fast) {
        return if large { NEAR_A_PRO } else { FAR_FROM_A_PRO };
    }
    let laptop = letters_and_digits(card).contains("LAPTOP");
    match rtx_model(card) {
        Some(4090 | 5090) if memory >= CARD_20_GB && !laptop => OF_A_PRO,
        Some(4080..=4099 | 5080..=5099) if large => NEAR_A_PRO,
        Some(3090 | 4070..=4079 | 5070..=5079) if large && !laptop => NEAR_A_PRO,
        _ => FAR_FROM_A_PRO,
    }
}

/// Whether so many are enough for a picture of 3840x2160.
pub(in crate::panels::f1) fn is_near_a_pro(pixels: f64) -> bool {
    pixels >= NEAR_A_PRO
}

/// A laptop's Radeon, by its number: the name has no word for it ("RX 7600M XT", "RX 6800S").
fn radeon_laptop(name: &str) -> bool {
    let number = |w: &str| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit());
    letters_and_digits(name).split_whitespace().any(|w| w.strip_suffix(['M', 'S']).is_some_and(number))
}

pub const NVIDIA: u32 = 0x10DE;
pub const AMD: u32 = 0x1002;
pub const INTEL: u32 = 0x8086;

/// The card the game runs on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gpu {
    /// Its full name as Windows gives it ("NVIDIA GeForce RTX 2070 SUPER").
    pub name: String,
    /// The PCI vendor id ([`NVIDIA`], [`AMD`], [`INTEL`]).
    pub vendor_id: u32,
    /// The PCI device id.
    pub device_id: u32,
    /// Its own memory in MB (`DedicatedVideoMemory`).
    pub dedicated_mb: u64,
    /// Windows' budget for its own memory now, in MB (`QueryVideoMemoryInfo`, local); `None`
    /// when not asked.
    pub budget_mb: Option<u64>,
}

impl Gpu {
    /// The maker, by the vendor id.
    pub fn vendor(&self) -> &'static str {
        match self.vendor_id {
            NVIDIA => "NVIDIA",
            AMD => "AMD",
            INTEL => "Intel",
            _ => "other",
        }
    }

    /// An NVIDIA RTX card's generation (20, 30, 40, 50) and whether it is a workstation card
    /// ([`rtx_generation`], which reads workstation names too).
    pub fn rtx(&self) -> Option<(u32, bool)> {
        if self.vendor_id != NVIDIA {
            return None;
        }
        rtx_generation(&self.name)
    }

    /// A laptop's card ("... Laptop GPU"): kept lower, as 8 GB laptops capped near 6.6 GB.
    pub fn laptop(&self) -> bool {
        self.name.to_ascii_lowercase().contains("laptop") || (self.vendor_id == AMD && radeon_laptop(&self.name))
    }

    /// The budget, or when unknown play-rig's estimate from the card's own memory (93.3 %).
    pub fn budget_or_estimate(&self) -> (u64, bool) {
        match self.budget_mb {
            Some(b) => (b, true),
            None => (self.dedicated_mb * 933 / 1000, false),
        }
    }
}

/// Whether the card's memory is mapped through a Resizable BAR: the window the CPU can write
/// into video memory through is larger than the old 256 MB ([`bar_of`], from Vulkan's memory
/// heaps; not checked in this build).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResizableBar {
    On,
    Off,
    /// Not checked, or the check failed ([`Hardware::rebar_why`] says why).
    #[default]
    Unknown,
}

/// The old BAR's size: a window of this much or less is not a Resizable BAR.
pub const BAR_SMALL_MB: u64 = 256;

/// Vulkan's memory flags [`bar_of`] reads (`VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT`,
/// `VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT`).
pub const VK_DEVICE_LOCAL: u32 = 1;
pub const VK_HOST_VISIBLE: u32 = 2;

/// The Resizable BAR state from a card's Vulkan memory types, each as (property flags, size in
/// bytes of its heap), and its own memory `vram_mb`: on when memory that is both in video memory
/// and writable by the CPU sits in a heap larger than [`BAR_SMALL_MB`], with the window's size
/// ("full" from 90 % of the card's memory on); off when that heap is 256 MB or smaller, or there
/// is none.
pub fn bar_of(types: &[(u32, u64)], vram_mb: u64) -> (ResizableBar, String) {
    let both = VK_DEVICE_LOCAL | VK_HOST_VISIBLE;
    let window_mb = types
        .iter()
        .filter(|(flags, _)| flags & both == both)
        .map(|(_, size)| size >> 20)
        .max();
    match window_mb {
        Some(mb) if mb > BAR_SMALL_MB => {
            let full = vram_mb > 0 && mb * 10 >= vram_mb * 9;
            let size = if full { "full" } else { "partial" };
            (
                ResizableBar::On,
                format!("CPU window into video memory {mb} MB ({size}; Vulkan)"),
            )
        }
        Some(mb) => (
            ResizableBar::Off,
            format!("CPU window into video memory {mb} MB, the old size (Vulkan)"),
        ),
        None => (
            ResizableBar::Off,
            "no video memory the CPU can write to (Vulkan)".to_owned(),
        ),
    }
}

/// The first Windows build with GPU upload heaps (D3D12's write-combined video memory the CPU
/// writes into directly; Agility SDK 1.613 post,
/// <https://devblogs.microsoft.com/directx/agility-sdk-1-613-0/>).
pub const UPLOAD_HEAP_BUILD: u32 = 26080;

/// Whether the game can use GPU upload heaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadHeaps {
    Yes,
    No,
    Unknown,
}

/// [`UploadHeaps`] from the Windows `build` and the Resizable BAR state, and why: a build
/// before [`UPLOAD_HEAP_BUILD`] lacks them whatever the BIOS says; on a new enough build they
/// need a Resizable BAR (and a driver that offers them, which only a D3D12 device can tell; not
/// asked here).
pub fn upload_heaps(build: Option<u32>, bar: ResizableBar) -> (UploadHeaps, String) {
    match (build, bar) {
        (None, _) => (
            UploadHeaps::Unknown,
            "the Windows build is not known".to_owned(),
        ),
        (Some(b), _) if b < UPLOAD_HEAP_BUILD => (
            UploadHeaps::No,
            format!(
                "this Windows build ({b}) is too old for GPU upload heaps (they need {UPLOAD_HEAP_BUILD})"
            ),
        ),
        (Some(b), ResizableBar::On) => (
            UploadHeaps::Yes,
            format!("Windows build {b} and a Resizable BAR (the driver decides too)"),
        ),
        (Some(b), ResizableBar::Off) => (
            UploadHeaps::No,
            format!("Windows build {b} has them, but they need a Resizable BAR"),
        ),
        (Some(b), ResizableBar::Unknown) => (
            UploadHeaps::Unknown,
            format!("Windows build {b} has them; the Resizable BAR is not known"),
        ),
    }
}

/// The main monitor's mode now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Monitor {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

/// What [`recommend`] decides from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hardware {
    /// The card the game runs on (`XIAOHU_NATIVE_ADAPTER`, else the one the monitor is on, else the
    /// the first by high-performance preference, as this build's host device takes it).
    pub gpu: Option<Gpu>,
    pub rebar: ResizableBar,
    /// How [`Hardware::rebar`] was found, or why it is not known.
    pub rebar_why: String,
    /// The Windows build (`CurrentBuildNumber`), for [`upload_heaps`].
    pub windows_build: Option<u32>,
    /// The PC's memory in MB.
    pub ram_mb: u64,
    /// The commit limit (memory and page files) and what is left of it now, in MB.
    pub commit_limit_mb: u64,
    pub commit_free_mb: u64,
    /// Hardware-accelerated GPU scheduling ([`hags`]), which DLSS frame generation needs on
    /// Windows; `None`: unknown (under Wine).
    pub hags: Option<bool>,
    pub monitor: Option<Monitor>,
}

/// A tier (see the module's table).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    T0,
    T1,
    T2,
    T3,
    T4,
}

impl Tier {
    /// The tier of a budget in MB.
    pub fn of_budget(mb: u64) -> Tier {
        match mb {
            0..CARD_6_GB_MB => Tier::T0,
            CARD_6_GB_MB..9_000 => Tier::T1,
            9_000..14_000 => Tier::T2,
            14_000..20_000 => Tier::T3,
            _ => Tier::T4,
        }
    }

    pub fn number(self) -> u8 {
        self as u8
    }

    /// Its budgets, in words.
    pub fn range(self) -> &'static str {
        match self {
            Tier::T0 => "under 6.3 GB",
            Tier::T1 => "6.3 to 9 GB",
            Tier::T2 => "9 to 14 GB",
            Tier::T3 => "14 to 20 GB",
            Tier::T4 => "20 GB and more",
        }
    }

    /// The F1 preset it starts from.
    pub fn base_preset(self) -> &'static str {
        match self {
            Tier::T0 => "ultra",
            Tier::T1 => "low",
            Tier::T2 => "medium",
            Tier::T3 => "veryhigh",
            Tier::T4 => "max",
        }
    }

    /// What its pick rests on.
    pub fn basis(self) -> &'static str {
        match self {
            Tier::T0 => "reckoned to fit, not measured on such a card",
            Tier::T1 => "reckoned from runs on an RTX 4070, not measured on such a card",
            Tier::T2 => "measured on an RTX 4070 12 GB, Dec 2026; other cards are reckoned from it",
            Tier::T3 => {
                "reckoned from an RTX 5080's logs and runs on an RTX 4070, Dec 2026"
            }
            Tier::T4 => "a guess from four player reports, Dec 2026, not measured",
        }
    }
}

/// The settings picked for a PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recommendation {
    /// The tier the settings are for: [`Recommendation::budget_tier`] after the caps.
    pub tier: Tier,
    /// The tier the budget alone gives.
    pub budget_tier: Tier,
    /// The budget, in MB, and whether Windows gave it (else estimated).
    pub budget_mb: u64,
    pub budget_known: bool,
    /// The card's RTX generation (20, 30, 40, 50), when it is an RTX card.
    pub rtx_series: Option<u32>,
    /// The F1 preset the tier starts from.
    pub base: &'static str,
    /// What F1's PRESETS shows: `base`, or `custom` when a row of it was changed.
    pub preset: &'static str,
    /// The F1 rows to set (key, stored value), PRESETS first, then the preset's rows, then the
    /// rest. Every key is an F1 row and every value one it lists.
    pub settings: Vec<(&'static str, &'static str)>,
    /// Why, one line a choice ("7.2 GB video memory budget -> tier 1 (5.5 to 9 GB)").
    pub reasons: Vec<String>,
    /// Warnings, and what play-rig would also do that no F1 row holds (not written).
    pub notes: Vec<String>,
    /// The main monitor, whose shape the picture gets ([`base_picks`]).
    pub monitor: Option<Monitor>,
}

impl Recommendation {
    /// The value picked for `key`, if any.
    pub fn get(&self, key: &str) -> Option<&'static str> {
        self.settings
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| *v)
    }
}

const CONSOLE: &str = "XIAOHU_NATIVE_MENU_CONSOLE";
const X_RES: &str = "XIAOHU_NATIVE_MENU_RES";
const S_RES: &str = "XIAOHU_NATIVE_MENU_S_RES";
const DLSS: &str = "XIAOHU_NATIVE_MENU_DLSS";
const RT: &str = "XIAOHU_NATIVE_MENU_RT";
const FRAMEGEN: &str = "XIAOHU_NATIVE_MENU_FRAMEGEN";
const FG_TYPE: &str = "XIAOHU_NATIVE_MENU_FG_TYPE";
/// From this rate of the screen on frame generation 2x is picked. The cap is the screen's rate divided by the pictures to a frame, so below it 2x
/// holds the game's own frames to 30 at 60 Hz and to 37 at 75 Hz. An RTX 4070 makes 44 with 2x and 53 without (2560x1440, DLSS Quality): from
/// 90 Hz on (some of those say 89) the cap takes nothing away.
const FG_LEAST_HZ: u32 = 85;
/// Memory from which rays are on by themselves with an RTX 50, in MB (`settings::classic::rays`).
const RAYS_LEAST_MB: u64 = 11 * 1024;
/// The commit play-rig wants free, and under which it makes the fewest pipelines at once.
const COMMIT_COMFORT_MB: u64 = 32 * 1024;
const COMMIT_TIGHT_MB: u64 = 26 * 1024;
/// Memory up to which a PC counts as a 16 GB one: under 20 GB, as in the launcher and in `system/ram.rs`.
const RAM_16_GB_MB: u64 = 20 * 1024 - 1;
/// ... and as a 32 GB one.
const RAM_32_GB_MB: u64 = 32 * 1024 + 512;
const PLAYERS: &str = "player reports, Dec 2026";

/// Whether a card of tier 2 draws Series X at 2560x1440 with DLSS Balanced in about 17 ms, as an RTX 4070 does (December 2026: 17.9 with rays, which
/// take 1.4 of them, and 0.5 more for the filtering and the sharpening a player has). An RTX 3060 has the memory for it and about half of the speed, and
/// a laptop's card has less of it than the desktop's of the same name.
fn fast_for_tier_2(gpu: &Gpu) -> bool {
    let of = |model: u32| match model / 100 {
        30 => model % 100 >= 80,
        40 | 50 => model % 100 >= 70,
        _ => false,
    };
    !gpu.laptop() && gpu.rtx().is_some_and(|(_, workstation)| !workstation) && rtx_model(&gpu.name).is_some_and(of)
}

/// The budget under which a card is one of 6 GB. (Those show 5.1 to 5.7 GB, by what Windows holds back, and fell into two tiers; one of 8 GB shows 7.0 to 7.5, a laptop's 6.6.)
const CARD_6_GB_MB: u64 = 6_500;
/// ... and one of 4 GB, which not even the lightest rows fit.
const CARD_4_GB_MB: u64 = 4_600;

fn gb(mb: u64) -> String {
    format!("{:.1} GB", mb as f64 / 1024.0)
}

/// Whether the picks, the presets and the suggestion for a card of 8 GB are what the launcher starts it with (`XIAOHU_NATIVE_CARD8_PICKS=1`; off by
/// itself: no card of 8 GB has run with them yet).
pub(in crate::panels::f1) fn small_picks() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_CARD8_PICKS"))
}

/// The settings for `hw`, with the reason for each.
pub fn recommend(hw: &Hardware) -> Recommendation {
    recommend_with(hw, small_picks())
}

fn recommend_with(hw: &Hardware, small_picks: bool) -> Recommendation {
    let mut reasons = Vec::new();
    let mut notes = Vec::new();
    let (budget_mb, budget_known) = hw.gpu.as_ref().map_or((0, false), Gpu::budget_or_estimate);
    let budget_tier = Tier::of_budget(budget_mb);
    match &hw.gpu {
        None => reasons.push(format!(
            "no card found -> tier {} ({})",
            budget_tier.number(),
            budget_tier.range()
        )),
        Some(_) if budget_known => reasons.push(format!(
            "{} video memory budget -> tier {} ({})",
            gb(budget_mb),
            budget_tier.number(),
            budget_tier.range()
        )),
        Some(g) => reasons.push(format!(
            "{} video memory budget, estimated from {} of the card's own -> tier {} ({})",
            gb(budget_mb),
            gb(g.dedicated_mb),
            budget_tier.number(),
            budget_tier.range()
        )),
    }

    // The caps.
    let rtx = hw.gpu.as_ref().and_then(Gpu::rtx);
    let mut tier = budget_tier;
    let mut cap = |most: Tier, why: String| {
        if tier > most {
            tier = most;
            reasons.push(format!("{why} -> at most tier {}", most.number()));
        }
    };
    if hw.ram_mb > 0 && hw.ram_mb <= RAM_16_GB_MB {
        cap(
            Tier::T1,
            format!(
                "{} of memory: 16 GB PCs sat near 10 fps and crashed in the city, whatever the card ({PLAYERS})",
                gb(hw.ram_mb)
            ),
        );
    }
    // (An RTX one of 12 GB or more is no 8 GB one: what is said of those is no reason to give it their picture. It draws as the slower cards of tier 2.)
    let laptop = hw.gpu.as_ref().is_some_and(Gpu::laptop);
    if laptop && rtx.is_some() && budget_tier >= Tier::T2 {
        cap(Tier::T2, "a laptop card of 12 GB or more: slower than the desktop's of its name (a guess)".to_owned());
    } else if laptop {
        cap(
            Tier::T1,
            format!("a laptop card: 8 GB laptops capped near 6.6 GB and stuttered ({PLAYERS})"),
        );
    }
    match (hw.gpu.as_ref(), rtx) {
        (_, Some((series, _))) if series <= 30 => cap(
            Tier::T2,
            format!(
                "RTX {series} series: fps follows the generation more than the memory, a 24 GB RTX 3090 ran like an 8 GB card ({PLAYERS})"
            ),
        ),
        (Some(g), None) if g.vendor_id != NVIDIA => cap(
            Tier::T2,
            format!(
                "an {} card: no player data on this layer yet, so the careful settings",
                g.vendor()
            ),
        ),
        (Some(_), None) => cap(Tier::T2, "an NVIDIA card without RTX: no DLSS".to_owned()),
        _ => {}
    }

    let fsr = hw.gpu.as_ref().filter(|g| tier == Tier::T2 && matches!(g.vendor_id, AMD | INTEL));
    // (A start without picks is a Series X on more than 8 GB: a pick is no step down from that where DLSS or FSR is to be had.)
    // (Held to tier 1 by the PC's memory alone. What that is short of is room for the console's world and its textures: at 1280x720 and at 1704x960
    // the same drive took the same 22 GB. So the card draws what it can.)
    let by_memory = tier == Tier::T1 && budget_tier >= Tier::T2 && !laptop;
    let base = if by_memory {
        "medium"
    } else if tier == Tier::T2 && (rtx.is_some() || fsr.is_some()) {
        "high"
    } else {
        tier.base_preset()
    };
    let base_rows = settings::preset_rows(base).unwrap_or(&[]);
    let mut rows: Vec<(&'static str, &'static str)> = base_rows.to_vec();
    let set =
        |rows: &mut Vec<(&'static str, &'static str)>, key: &'static str, value: &'static str| {
            match rows.iter_mut().find(|(k, _)| *k == key) {
                Some(row) => row.1 = value,
                None => rows.push((key, value)),
            }
        };
    reasons.push(format!(
        "tier {}: preset {} ({})",
        tier.number(),
        base.to_uppercase(),
        if by_memory { "the PC's memory holds it, not the card" } else { tier.basis() }
    ));

    match tier {
        // (A card of 6 GB, as in the launcher. The second level less saves some 170 MiB more, which it does not need.)
        Tier::T0 if budget_mb >= CARD_4_GB_MB => {
            set(&mut rows, "XIAOHU_NATIVE_TEXTURE_QUALITY", "half");
            reasons.push("a card of 6 GB: Series S at 960x540, textures one level down: about 4.5 GB of a little over 5".to_owned());
        }
        Tier::T0 if rtx.is_some() => {
            // (640x360 is no help: an RX 6950 XT took 17.2 ms with it and 17.9 with 1280x720, for most of a frame does not hang on the pixels.)
            reasons.push("tier 0: Series S at 960x540 with DLSS Performance and low textures".to_owned());
        }
        // (Full textures cost no time while they fit, and they do.)
        Tier::T1 if rtx.is_some() && (hw.ram_mb == 0 || hw.ram_mb > RAM_16_GB_MB) => {
            set(&mut rows, "XIAOHU_NATIVE_TEXTURE_QUALITY", "");
            reasons.push("tier 1: Series S at 1120x624 with DLSS Balanced and full textures: about 5.2 GB".to_owned());
        }
        Tier::T2 if rtx.is_some() => {
            reasons.push("tier 2: Series X".to_owned());
            // (By the memory, not by the generation: Series X at 2560x1440 with Quality, no rays and whole textures needs 6.7 to 7.0 GiB.)
            set(&mut rows, "XIAOHU_NATIVE_TEXTURE_QUALITY", "");
        }
        Tier::T2 if fsr.is_some() => {
            reasons.push("tier 2: Series X with FSR".to_owned());
            // (Whole textures at 2560x1440 with Quality need about 7 GB without rays: a card of 12 GB has 4 to spare.)
            if budget_mb >= 10_500 {
                set(&mut rows, "XIAOHU_NATIVE_TEXTURE_QUALITY", "");
            }
        }
        Tier::T3 => {
            set(&mut rows, DLSS, "quality");
            reasons.push("tier 3: DLSS Quality".to_owned());
        }
        _ => {}
    }
    let height = hw.monitor.map(|m| m.height).filter(|h| *h > 0);
    // Tier 2 by the card's speed and the screen's shape. (Quality at 2560x1440 took the RTX 4070 17.7 ms without rays, and most looks at it were
    // under 60 fps. 32:9 has twice the pixels.)
    let slower = tier == Tier::T2 && rtx.is_some() && !hw.gpu.as_ref().is_some_and(fast_for_tier_2);
    if tier == Tier::T2 && rtx.is_some() {
        let mode = match hw.monitor {
            Some(m) if m.height > 0 && m.width >= 3 * m.height => "performance",
            Some(m) if !slower && (1..1440).contains(&m.height) => "quality",
            _ => "balanced",
        };
        set(&mut rows, DLSS, mode);
        reasons.push(format!(
            "{}: DLSS {mode}",
            if slower { "a card slower than an RTX 4070: Series X at 1080 lines" } else { "a card about as fast as an RTX 4070 or faster" }
        ));
    }
    if tier >= Tier::T3 || (tier == Tier::T2 && (rtx.is_some() || fsr.is_some())) {
        // 4K only where the monitor shows it (or is unknown); else what it has the lines for.
        let res = match height {
            _ if slower => "1080to1440",
            Some(h) if h < 1440 => "1080to1440",
            Some(h) if h < 2160 => "1440",
            _ if tier == Tier::T4 => "4k",
            _ => "1440",
        };
        if !rows.contains(&(X_RES, res)) {
            set(&mut rows, X_RES, res);
            match height {
                Some(h) => {
                    reasons.push(format!("Series X picture {res}: the monitor has {h} lines"))
                }
                None => reasons.push(format!("Series X picture {res}")),
            }
        }
    }
    if rows.contains(&(X_RES, "4k")) {
        // (An RTX 5080 took 40 ms with all of 4K drawn, and 24 to 27 with Quality.)
        set(&mut rows, DLSS, "quality");
        reasons.push("4K: DLSS Quality, as all of its pixels are too many for the cards there are".to_owned());
    }
    // (The picks have no row for rays: they stay as they are, and the reason says what that is.)
    let rays_by_itself = rtx.is_some_and(|(series, _)| series >= 50) && hw.gpu.as_ref().is_some_and(|g| g.dedicated_mb >= RAYS_LEAST_MB);
    if rays_by_itself || rows.iter().any(|(k, v)| *k == RT && *v != "off") {
        set(&mut rows, RT, "off");
        reasons.push(format!(
            "ray tracing left as it is: unless chosen otherwise it is {} with this card; F1 RAY TRACING changes it",
            if rays_by_itself { "on" } else { "off" }
        ));
    }
    // What is drawn goes by how fast the card is as well: 16 GB are on cards of very different speed. (An RTX 5080 took 24 to 29 ms at 4K with
    // Quality and Ray Reconstruction, which alone was 5.2, and an RTX 4070 17.9 and 19.5 ms at 2560x1440 with Balanced and Quality; the rest is
    // reckoned from these. At 1920x1080 Quality stays: what Balanced draws there is under a million pixels.)
    let slow = hw.gpu.as_ref().and_then(|g| rtx_model(&g.name)).is_some_and(|model| model % 100 == 60);
    let shows_4k = hw.monitor.is_some_and(|m| m.height >= 2160 && m.width < 2 * m.height);
    if tier == Tier::T3 && slow {
        // (As the launcher starts them.)
        set(&mut rows, X_RES, "1080to1440");
        reasons.push("much memory on a slower card: Series X at 1080 lines".to_owned());
    } else if tier == Tier::T3 && shows_4k {
        // 1920x1080 is drawn, more than Quality draws for 2560x1440, and the screen gets its own size.
        set(&mut rows, X_RES, "4k");
        set(&mut rows, DLSS, "performance");
        reasons.push("a 4K monitor: 3840x2160 with DLSS Performance".to_owned());
    } else if tier == Tier::T3 && height.is_some_and(|lines| lines < 1440) {
        // (Two million pixels: fewer than Quality draws for 4K.)
        set(&mut rows, DLSS, "dlaa");
        reasons.push("a monitor of less than 1440 lines: all of its pixels are drawn (DLAA)".to_owned());
    }

    match (hw.gpu.as_ref(), rtx) {
        (Some(_), Some((series, _))) => reasons.push(format!("RTX {series} series: DLSS")),
        (Some(g), None) if fsr.is_some() => {
            let pace = pace(&g.name);
            let wide = hw.monitor.is_some_and(|m| m.height > 0 && m.width >= 2 * m.height);
            if pace == Pace::Slow {
                set(&mut rows, X_RES, "1080to1440");
            }
            // (Under a million pixels a smaller picture saves little: at 1080 lines it is Quality.)
            if wide || (pace == Pace::Middle && height.is_none_or(|lines| lines >= 1440)) {
                set(&mut rows, DLSS, "balanced");
            }
            reasons.push(format!(
                "an {} card: FSR, and the picture by how fast the card is ({})",
                g.vendor(),
                match pace {
                    Pace::Fast => "2560x1440 at the most",
                    Pace::Middle => "2560x1440 at the most, with Balanced there",
                    Pace::Slow => "1920x1080",
                }
            ));
        }
        (gpu, _) => {
            set(&mut rows, CONSOLE, "series-s");
            // (A GTX 16 with 6 GB: 960x540, as the launcher has it.)
            let least = tier == Tier::T0 && gpu.is_some_and(|g| g.vendor_id == NVIDIA);
            set(&mut rows, S_RES, if least { "540" } else { "720" });
            set(&mut rows, DLSS, if least { "performance" } else { "off" });
            let what = match gpu {
                Some(g) if g.vendor_id == NVIDIA => "an NVIDIA card without RTX".to_owned(),
                Some(g) => format!("an {} card", g.vendor()),
                None => "no card found".to_owned(),
            };
            // (A Radeon or an Arc of 8 GB: as the launcher starts it. An RX 6600 is slower than the RTX 4060, which has Balanced here.)
            let as_started = small_picks && tier == Tier::T1 && !by_memory && gpu.is_some_and(|g| matches!(g.vendor_id, AMD | INTEL));
            if as_started {
                set(&mut rows, S_RES, "626");
                set(&mut rows, DLSS, "balanced");
                if hw.ram_mb == 0 || hw.ram_mb > RAM_16_GB_MB {
                    set(&mut rows, "XIAOHU_NATIVE_TEXTURE_QUALITY", "");
                }
            }
            reasons.push(format!(
                "{what}: no DLSS, so Series S at {} with a 1920x1080 picture (FSR)",
                if least {
                    "960x540"
                } else if as_started {
                    "1120x624"
                } else {
                    "1280x720"
                }
            ));
            if gpu.is_some_and(|g| matches!(g.vendor_id, AMD | INTEL)) {
                reasons.push(format!(
                    "no player data for {} cards with numbers to tier them (AMD: four reports, Intel Arc: none; {PLAYERS})",
                    gpu.map_or("", Gpu::vendor)
                ));
            }
        }
    }

    let mut extra: Vec<(&'static str, &'static str)> = Vec::new();
    // (0 and 1 are "the screen's own": not known.)
    let slow_screen = hw.monitor.map(|m| m.refresh_hz).filter(|hz| (2..FG_LEAST_HZ).contains(hz));
    match rtx {
        Some((series, _)) if series >= 40 => {
            if hw.hags == Some(false) {
                extra.push((FRAMEGEN, "0"));
                reasons.push(format!(
                    "RTX {series} series: frame generation off, GPU scheduling is off (DLSS frame generation needs it)"
                ));
            } else if by_memory {
                extra.push((FRAMEGEN, "0"));
                reasons.push(format!("RTX {series} series: frame generation off with {} of memory, not measured there", gb(hw.ram_mb)));
            } else if tier < Tier::T2 {
                extra.push((FRAMEGEN, "0"));
                reasons.push(format!(
                    "RTX {series} series: frame generation off at tier {}, its room starves the textures under 9 GB (measured on 8 GB; {PLAYERS})",
                    tier.number()
                ));
            } else if let Some(hz) = slow_screen {
                extra.push((FRAMEGEN, "0"));
                reasons.push(format!(
                    "RTX {series} series: frame generation off, the screen shows {hz} pictures a second and 2x would hold the game's own frames to {}",
                    (hz / 2).max(30)
                ));
            } else {
                extra.push((FRAMEGEN, "2"));
                extra.push((FG_TYPE, "auto"));
                reasons.push(format!(
                    "RTX {series} series with GPU scheduling {}: DLSS frame generation 2x",
                    if hw.hags.is_some() { "on" } else { "unknown (Wine)" }
                ));
            }
        }
        Some((series, _)) => {
            extra.push((FRAMEGEN, "0"));
            reasons.push(format!(
                "RTX {series} series: frame generation off (no DLSS frame generation; FSR 3 in F1 if wanted)"
            ));
        }
        None => {
            extra.push((FRAMEGEN, "0"));
            reasons
                .push("frame generation off (FSR 3 frame generation in F1 if wanted)".to_owned());
        }
    }
    // The Resizable BAR changes no pick (play-rig has no rule for it): a note.
    match hw.rebar {
        ResizableBar::On => notes.push(format!("Resizable BAR on: {} (changes no setting)", hw.rebar_why)),
        ResizableBar::Off if tier <= Tier::T1 => notes.push(format!(
            "Resizable BAR off ({}), as on the measured tier 1 PC; turning it on in the BIOS is not measured here (changes no setting)",
            hw.rebar_why
        )),
        ResizableBar::Off => notes.push(format!("Resizable BAR off: {} (changes no setting)", hw.rebar_why)),
        ResizableBar::Unknown => notes.push(format!(
            "Resizable BAR not known: {}; the game says so at start (changes no setting)",
            hw.rebar_why
        )),
    }

    notes.push(format!(
        "expect about 12-30 fps before frame generation on any card; a higher tier buys picture and frame generation, not base fps ({PLAYERS})"
    ));
    if hw.commit_free_mb > 0 && hw.commit_free_mb < COMMIT_TIGHT_MB {
        notes.push(format!(
            "only {} of commit free: play-rig would set XIAOHU_NATIVE_PIPELINE_WORKERS=2 (no F1 row; not written)",
            gb(hw.commit_free_mb)
        ));
    } else if hw.commit_free_mb > 0 && hw.commit_free_mb < COMMIT_COMFORT_MB {
        notes.push(format!(
            "{} of commit free, under the 32 GB the game wants: play-rig would set XIAOHU_NATIVE_PIPELINE_WORKERS=4 (no F1 row; not written)",
            gb(hw.commit_free_mb)
        ));
    }
    let series_x = rows.iter().any(|(k, v)| *k == CONSOLE && *v == "series-x");
    if series_x && hw.ram_mb > 0 && hw.ram_mb <= RAM_32_GB_MB {
        notes.push(format!(
            "Series X with {} of memory: 32 GB PCs ran out of memory and swapped at Series X 4K; a 40-80 GB page file is what players used ({PLAYERS})",
            gb(hw.ram_mb)
        ));
    }

    let preset = if rows.as_slice() == base_rows {
        base
    } else {
        "custom"
    };
    if preset == "custom" {
        reasons.push(format!(
            "PRESETS shows CUSTOM: rows of {} were changed above",
            base.to_uppercase()
        ));
    }
    let mut all = vec![(settings::PRESET, preset)];
    all.extend(rows);
    all.extend(extra);
    Recommendation {
        tier,
        budget_tier,
        budget_mb,
        budget_known,
        rtx_series: rtx.map(|(series, _)| series),
        base,
        preset,
        settings: all,
        reasons,
        notes,
        monitor: hw.monitor,
    }
}

/// The memory play-rig keeps for DLSS frame generation (`$FrameGenVramMB`, 2300 MB).
const FRAMEGEN_VRAM_MB: u64 = 2300;

/// Switches chosen at each start from the PC and never saved: `(switch, value, reason)`.
///
/// These are not the saved picks of [`recommend`] (the F1 rows the player may change): they are
/// engine switches, worked out again at every start from what the PC has free right then, and
/// they sit below everything the player set (the settings file, `--set`). Only
/// `scripts\play-rig.ps1`'s two rules, copied with the same thresholds, and nothing else:
///
/// * `XIAOHU_NATIVE_TEXTURE_ROOM_PERCENT` (play-rig.ps1 lines 450-463): with frame generation at 2x or
///   more, the card's budget (93.3 % of its own memory) less 2300 MB for frame generation, as a
///   percent of the budget, rounded down and held to 80..=90; set only when above 80 (a 12 GB card
///   gets the layer's own 80).
/// * `XIAOHU_NATIVE_PIPELINE_WORKERS` (lines 473-478): `2` under 26 GB of commit free, `4` under 32 GB
///   (the figure rounded to 0.1 GB, as the script does); the layer's own choice above that. A
///   commit figure of 0 is "not known" here and sets nothing.
///
/// `framegen_x` is the frame generation factor this start runs with (0 off).
pub fn per_start(hw: &Hardware, framegen_x: u32) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    if framegen_x >= 2
        && let Some(gpu) = &hw.gpu
        && gpu.dedicated_mb > 0
    {
        let budget = gpu.dedicated_mb as f64 * 0.933;
        let percent = (100.0 * (budget - FRAMEGEN_VRAM_MB as f64) / budget)
            .floor()
            .clamp(80.0, 90.0) as u32;
        if percent > 80 {
            out.push((
                "XIAOHU_NATIVE_TEXTURE_ROOM_PERCENT",
                percent.to_string(),
                format!(
                    "{:.0} GB card, about {:.1} GB kept for frame generation instead of the 12 GB card's fifth (play-rig)",
                    gpu.dedicated_mb as f64 / 1024.0,
                    (100 - percent) as f64 * budget / 100.0 / 1024.0
                ),
            ));
        }
    }
    if hw.commit_free_mb > 0 {
        let free = (hw.commit_free_mb as f64 / 1024.0 * 10.0).round() / 10.0;
        let (tight, comfort) = (
            (COMMIT_TIGHT_MB / 1024) as f64,
            (COMMIT_COMFORT_MB / 1024) as f64,
        );
        if free < tight {
            out.push((
                "XIAOHU_NATIVE_PIPELINE_WORKERS",
                "2".to_owned(),
                format!("only {free:.1} GB of commit free (play-rig)"),
            ));
        } else if free < comfort {
            out.push((
                "XIAOHU_NATIVE_PIPELINE_WORKERS",
                "4".to_owned(),
                format!(
                    "{free:.1} GB of commit free, under the {} GB the game wants (play-rig)",
                    comfort as u32
                ),
            ));
        }
    }
    out
}


// ------------------------------------------------------------ onto this build's rows

/// This build's rows auto-detect sets, by their keys: the console (the menu's own file) and the
/// title's settings (`settings.ini`).
pub const CONSOLE_ROW: &str = "console";
pub const RESOLUTION_ROW: &str = "resolution";
pub const MODE_ROW: &str = "upscaler_mode";
pub const FRAMEGEN_ROW: &str = "frame_generation";
pub const TEXTURE_ROW: &str = "texture_detail";
/// Every row [`base_picks`] gives, in its order.
pub const ROWS: [&str; 5] = [CONSOLE_ROW, RESOLUTION_ROW, MODE_ROW, FRAMEGEN_ROW, TEXTURE_ROW];

/// The picks of `rec` on this build's rows, `(row, value)`, in [`ROWS`]' order. Xiaohu Native's rows
/// without one here are left out: ray tracing (always off in the picks; this build has no ray
/// tracing row), the frame generator's type (auto, this build's default), PRESETS and the
/// lighting rows (not in this build).
///
/// - console: as picked;
/// - output size: Series S 1920x1080 (Xiaohu Native's Series S picture), Series X 2560x1440, 1920x1080 on a monitor of fewer lines, or
///   3840x2160 where Xiaohu Native picks its 4K picture;
/// - upscaler mode: Xiaohu Native's DLSS mode (DLAA is native; DLSS off, the cards without DLSS, plays
///   1280x720 of 1920x1080, which is quality); the upscaler itself stays this build's default
///   (DLSS on NVIDIA, else FSR);
/// - frame generation: off or 2x as picked;
/// - texture detail: Xiaohu Native's LOW (quarter size) is two levels down, HIGH, MEDIUM and HALF are
///   one, the full textures stay full.
pub fn base_picks(rec: &Recommendation) -> Vec<(&'static str, &'static str)> {
    let console = rec.get(CONSOLE).unwrap_or("series-x");
    let resolution = match (console, rec.get(X_RES)) {
        ("series-s", _) => "1920x1080",
        (_, Some("4k")) => "3840x2160",
        // (A monitor of fewer lines than 1440: no larger picture than it shows.)
        (_, Some("1080to1440")) => "1920x1080",
        _ => "2560x1440",
    };
    // (On a wide monitor as many lines in its shape, as the first start has it.)
    let resolution = rec.monitor.map_or(resolution, |m| crate::settings::filling(resolution, (m.width, m.height), rec.tier <= Tier::T1));
    let mode = match rec.get(DLSS) {
        Some("balanced") => "balanced",
        Some("performance") => "performance",
        Some("ultraperformance") => "ultra performance",
        Some("dlaa") => "native",
        _ => "quality",
    };
    let framegen = match rec.get(FRAMEGEN) {
        Some("2") => "2x",
        _ => "off",
    };
    let texture = match rec.get("XIAOHU_NATIVE_TEXTURE_QUALITY") {
        Some("low") => "2 levels down",
        Some("half" | "medium" | "high") => "1 level down",
        _ => "full",
    };
    vec![
        (CONSOLE_ROW, console),
        (RESOLUTION_ROW, resolution),
        (MODE_ROW, mode),
        (FRAMEGEN_ROW, framegen),
        (TEXTURE_ROW, texture),
    ]
}

/// How [`to_write`] treats the player's saved rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// Only rows the player has not saved. The picture rows (the ones a Xiaohu Native preset sets: the
    /// console, the output size, the upscaler's mode, texture detail) go together: one of them
    /// saved keeps all of them as the player has them.
    Unset,
    /// Every row of the recommendation (the player asked to apply it).
    All,
}

/// Whether `key` is one of the rows a Xiaohu Native preset sets.
fn picture_row(key: &str) -> bool {
    matches!(key, CONSOLE_ROW | RESOLUTION_ROW | MODE_ROW | TEXTURE_ROW)
}

/// The value saved for `key` in `lines` (its last line).
pub fn saved<'a>(lines: &'a [(String, String)], key: &str) -> Option<&'a str> {
    lines.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// The rows of `picks` to write over the saved `lines`, and the keys left as the player has
/// them.
pub fn to_write(
    picks: &[(&'static str, &'static str)],
    lines: &[(String, String)],
    fill: Fill,
) -> (Vec<(&'static str, &'static str)>, Vec<&'static str>) {
    if fill == Fill::All {
        return (picks.to_vec(), Vec::new());
    }
    let has = |key: &str| saved(lines, key).is_some();
    let picture_saved = lines.iter().any(|(k, _)| picture_row(k));
    let (mut write, mut kept) = (Vec::new(), Vec::new());
    for &(key, value) in picks {
        if has(key) || (picture_saved && picture_row(key)) {
            kept.push(key);
        } else {
            write.push((key, value));
        }
    }
    (write, kept)
}

/// The menu file's key that says what auto-detect last wrote:
/// `tier=1;console=series-s;upscaler_mode=performance;...`.
pub const AUTO_KEY: &str = "auto";
/// The menu file's key set once the first start's offer was made (answered or not).
pub const OFFERED_KEY: &str = "auto_offered";

/// What auto-detect last wrote, from [`AUTO_KEY`]'s value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoMark {
    /// The tier it picked for.
    pub tier: Option<u8>,
    /// The rows it wrote, with the values it wrote.
    pub picks: Vec<(String, String)>,
}

impl AutoMark {
    /// The value auto-detect wrote for `key`, if it wrote one.
    pub fn pick(&self, key: &str) -> Option<&str> {
        self.picks.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

/// The mark in `value` (`None`: auto-detect never wrote).
pub fn auto_mark(value: Option<&str>) -> Option<AutoMark> {
    let value = value.filter(|v| !v.is_empty())?;
    let mut mark = AutoMark::default();
    for part in value.split(';') {
        match part.split_once('=') {
            Some(("tier", t)) => mark.tier = t.trim().parse().ok(),
            Some((k, v)) if ROWS.contains(&k.trim()) => mark.picks.push((k.trim().to_owned(), v.trim().to_owned())),
            _ => {}
        }
    }
    Some(mark)
}

/// [`AUTO_KEY`]'s value for the rows `written` at `tier`.
pub fn auto_mark_value(tier: Tier, written: &[(&str, &str)]) -> String {
    let mut value = format!("tier={}", tier.number());
    for (k, v) in written {
        value.push_str(&format!(";{k}={v}"));
    }
    value
}

/// Where a row's value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Not saved: the build's own default.
    Unset,
    /// As auto-detect last wrote it.
    Auto,
    /// Set or changed by the player (in F1 or by hand).
    Player,
}

/// Where the value of `key` in the saved `lines` comes from, by the `mark`.
pub fn origin(key: &str, lines: &[(String, String)], mark: Option<&AutoMark>) -> Origin {
    let Some(value) = saved(lines, key) else {
        return Origin::Unset;
    };
    match mark {
        Some(mark) if mark.pick(key) == Some(value) => Origin::Auto,
        _ => Origin::Player,
    }
}

/// A row a write changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub key: &'static str,
    /// Its value before (`None`: not saved), and where that came from.
    pub old: Option<String>,
    pub was: Origin,
    pub new: &'static str,
}

/// The rows of `write` whose value differs from the saved `lines` (old -> new).
pub fn changes(lines: &[(String, String)], write: &[(&'static str, &'static str)], mark: Option<&AutoMark>) -> Vec<Change> {
    write
        .iter()
        .filter(|(k, v)| saved(lines, k) != Some(*v))
        .map(|&(key, new)| Change { key, old: saved(lines, key).map(str::to_owned), was: origin(key, lines, mark), new })
        .collect()
}

/// The line to show the player after auto-detect wrote its picks.
pub fn summary(rec: &Recommendation) -> String {
    format!(
        "Auto-detected base settings for your PC: tier {} ({} video memory), preset {} - {}. You can change any of them, or run auto-detect again (F1, Tools).",
        rec.tier.number(),
        gb(rec.budget_mb),
        rec.preset.to_uppercase(),
        rec.reasons.join("; ")
    )
}

/// The same as one short line for F1's box, without the reasons:
/// "Preset low for 7.2 GB video memory, RTX 20 series".
pub fn short_summary(rec: &Recommendation) -> String {
    let card = rec.rtx_series.map_or_else(String::new, |s| format!(", RTX {s} series"));
    format!("Preset {} for {} video memory{card}", rec.preset, gb(rec.budget_mb))
}

// ------------------------------------------------------------ the PC

/// [`detect_in_game`].
#[cfg(windows)]
pub fn detect() -> Hardware {
    detect_in_game()
}

/// The PC as the game will see it. Cheap (DXGI, the registry, a display query); no D3D12
/// device is made, and no Vulkan loader (the Resizable BAR is left unknown).
#[cfg(windows)]
pub fn detect_in_game() -> Hardware {
    let (ram_mb, commit_limit_mb, commit_free_mb) = memory();
    Hardware {
        gpu: gpu(),
        rebar: ResizableBar::Unknown,
        rebar_why: "not checked inside the game".to_owned(),
        windows_build: windows_build(),
        ram_mb,
        commit_limit_mb,
        commit_free_mb,
        hags: hags(),
        monitor: monitor(),
    }
}

/// The card the game draws with (`crate::render`), with its name and own memory in bytes: on a laptop not the one in the processor.
#[cfg(windows)]
fn hardware_adapter() -> Option<(windows::Win32::Graphics::Dxgi::IDXGIAdapter1, String, u64)> {
    crate::render::card_to_be()
}

#[cfg(windows)]
fn gpu() -> Option<Gpu> {
    use windows::Win32::Graphics::Dxgi::{DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3};
    use windows::core::Interface;
    let (adapter, name, own) = hardware_adapter()?;
    // SAFETY: plain DXGI queries that fill our structures.
    unsafe {
        let desc = adapter.GetDesc1().ok()?;
        let budget_mb = adapter.cast::<IDXGIAdapter3>().ok().and_then(|a| {
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            a.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info).ok()?;
            (info.Budget > 0).then_some(info.Budget >> 20)
        });
        Some(Gpu {
            name: name.trim().to_owned(),
            vendor_id: desc.VendorId,
            device_id: desc.DeviceId,
            dedicated_mb: own >> 20,
            budget_mb,
        })
    }
}

/// The PC's memory, the commit limit and what is left of it, in MB.
#[cfg(windows)]
fn memory() -> (u64, u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain data the call fills in.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: a sized structure.
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return (0, 0, 0);
    }
    (m.ullTotalPhys >> 20, m.ullTotalPageFile >> 20, m.ullAvailPageFile >> 20)
}

/// The Windows build (`CurrentBuildNumber`), for [`upload_heaps`].
#[cfg(windows)]
pub(crate) fn windows_build() -> Option<u32> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, value) = (wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"), wide("CurrentBuildNumber"));
    let mut out = [0u16; 32];
    let mut bytes = std::mem::size_of_val(&out) as u32;
    // SAFETY: NUL-terminated names and room for a short string.
    let status = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), out.as_mut_ptr().cast(), &mut bytes)
    };
    if status != 0 {
        return None;
    }
    let len = out.iter().position(|&c| c == 0).unwrap_or(out.len());
    String::from_utf16_lossy(&out[..len]).trim().parse().ok()
}

/// Hardware-accelerated GPU scheduling on the card the game runs on, as Windows' graphics
/// kernel says it; where that cannot be asked (before Windows 10 2004, Wine), the registry.
///
/// The registry alone said "off" on a Windows 11 PC (build 26300, RTX 4070 Ti, driver 621.01)
/// that has no `HwSchMode` value and has scheduling on (the kernel: supported 1, enabled 1,
/// enabled by default 0), and the picks turned frame generation off there.
///
/// Under Wine: unknown. Proton sets no `HwSchMode`, so the registry said "off" and the picks
/// turned frame generation off on every Linux PC, while DLSS frame generation 2x runs there
/// (Proton Experimental 11.0-20261209, RTX 5080, NVIDIA 620.85.02, 2026-12-14).
#[cfg(windows)]
fn hags() -> Option<bool> {
    if on_wine() {
        return None;
    }
    kernel_hags().or_else(registry_hags)
}

/// `D3DKMT_WDDM_2_7_CAPS`: bit 0 `HwSchSupported`, bit 1 `HwSchEnabled`, bit 2
/// `HwSchEnabledByDefault`.
#[cfg(any(windows, test))]
fn hags_enabled(caps: u32) -> bool {
    caps & 2 != 0
}

/// Whether we run under Wine (ntdll exports `wine_get_version`).
#[cfg(windows)]
pub(crate) fn on_wine() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    // SAFETY: plain lookups in ntdll, always loaded.
    unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
    }
}

#[cfg(windows)]
fn kernel_hags() -> Option<bool> {
    use windows_sys::Wdk::Graphics::Direct3D::{
        D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO, D3DKMT_WDDM_2_7_CAPS, D3DKMTCloseAdapter,
        D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, KMTQAITYPE_WDDM_2_7_CAPS,
    };
    use windows_sys::Win32::Foundation::LUID;
    // Wine's gdi32 has no D3DKMTQueryAdapterInfo before Wine 9: a call there faults.
    if on_wine() {
        return None;
    }
    let (adapter, ..) = hardware_adapter()?;
    // SAFETY: a plain DXGI query.
    let luid = unsafe { adapter.GetDesc1() }.ok()?.AdapterLuid;
    let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: LUID { LowPart: luid.LowPart, HighPart: luid.HighPart }, hAdapter: 0 };
    // SAFETY: a structure of ours the call fills in.
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut open) } != 0 {
        return None;
    }
    let mut caps = D3DKMT_WDDM_2_7_CAPS::default();
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: open.hAdapter,
        Type: KMTQAITYPE_WDDM_2_7_CAPS,
        pPrivateDriverData: (&raw mut caps).cast(),
        PrivateDriverDataSize: size_of::<D3DKMT_WDDM_2_7_CAPS>() as u32,
    };
    // SAFETY: the adapter opened above and room for the caps asked for.
    let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
    // SAFETY: the handle opened above, closed once.
    unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter }) };
    // SAFETY: the caps are one DWORD, and every bit pattern is one.
    (status == 0).then(|| hags_enabled(unsafe { caps.Anonymous.Value }))
}

/// `HwSchMode` = 2. No value: off.
#[cfg(windows)]
fn registry_hags() -> Option<bool> {
    use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, value) = (wide(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers"), wide("HwSchMode"));
    let mut out = 0u32;
    let mut bytes = 4u32;
    // SAFETY: NUL-terminated names and room for a DWORD.
    let status = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&raw mut out).cast(), &mut bytes)
    };
    match status {
        0 => Some(out == 2),
        ERROR_FILE_NOT_FOUND => Some(false),
        _ => None,
    }
}

/// The main monitor's mode now.
#[cfg(windows)]
fn monitor() -> Option<Monitor> {
    use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    // SAFETY: plain data the call fills in.
    let mut mode: DEVMODEW = unsafe { std::mem::zeroed() };
    mode.dmSize = size_of::<DEVMODEW>() as u16;
    // SAFETY: a sized structure the call fills in; no device name: the main monitor.
    let ok = unsafe { EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut mode) } != 0;
    (ok && mode.dmPelsHeight > 0).then_some(Monitor { width: mode.dmPelsWidth, height: mode.dmPelsHeight, refresh_hz: mode.dmDisplayFrequency })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Little memory holds the console and the textures, not how much the card draws.
    #[test]
    fn a_large_card_in_a_pc_with_little_memory_draws_what_it_can() {
        for (name, vendor, gb) in [("NVIDIA GeForce RTX 4070", NVIDIA, 12), ("NVIDIA GeForce RTX 4090", NVIDIA, 24), ("AMD Radeon RX 9070 XT", AMD, 16)] {
            // (18 GB: a PC with 16 and 4, less what its own graphics take.)
            for ram in [12, 16, 18] {
                assert_eq!(picks(name, vendor, gb, ram, 1440), ["series-s", "1920x1080", "quality", "off", "1 level down"], "{name}, {ram} GB");
            }
        }
        // A small card is what it was, however much memory there is.
        for name in ["NVIDIA GeForce RTX 4060", "NVIDIA GeForce RTX 3070"] {
            assert_eq!(picks(name, NVIDIA, 8, 16, 1440)[..4], picks(name, NVIDIA, 8, 32, 1440)[..4], "{name}");
        }
        assert_eq!(picks("NVIDIA GeForce RTX 4070", NVIDIA, 12, 24, 1440)[0], "series-x", "24 GB are enough");
    }

    fn picks(name: &str, vendor_id: u32, gb: u64, ram_gb: u64, lines: u32) -> [&'static str; 5] {
        let gpu = Gpu { name: name.into(), vendor_id, dedicated_mb: gb * 1024, ..Gpu::default() };
        let monitor = Monitor { width: lines * 16 / 9, height: lines, refresh_hz: 144 };
        let hw = Hardware { gpu: Some(gpu), ram_mb: ram_gb * 1024, hags: Some(true), monitor: Some(monitor), ..Hardware::default() };
        let all = base_picks(&recommend(&hw));
        ROWS.map(|row| all.iter().find(|(key, _)| *key == row).unwrap().1)
    }

    #[test]
    fn a_small_radeon_is_picked_what_the_launcher_starts_it_with() {
        let of = |name: &str, vendor_id: u32, gb: u64, ram_gb: u64, small_picks: bool| {
            let gpu = Gpu { name: name.into(), vendor_id, dedicated_mb: gb * 1024, ..Gpu::default() };
            let hw = Hardware { gpu: Some(gpu), ram_mb: ram_gb * 1024, ..Hardware::default() };
            let all = base_picks(&recommend_with(&hw, small_picks));
            ROWS.map(|row| all.iter().find(|(key, _)| *key == row).unwrap().1)
        };
        for name in ["AMD Radeon RX 6600", "AMD Radeon RX 7600"] {
            assert_eq!(of(name, AMD, 8, 32, true), ["series-s", "1920x1080", "balanced", "off", "full"], "{name}");
            assert_eq!(of(name, AMD, 8, 16, true), ["series-s", "1920x1080", "balanced", "off", "1 level down"], "{name}, 16 GB");
            assert_eq!(of(name, AMD, 8, 32, false), ["series-s", "1920x1080", "quality", "off", "1 level down"], "{name}, off");
        }
        // Every other card is what it was: also a large one that the PC's memory holds.
        for (name, vendor, gb, ram) in [
            ("AMD Radeon RX 9070 XT", AMD, 16, 16),
            ("AMD Radeon RX 6700 XT", AMD, 12, 32),
            ("NVIDIA GeForce RTX 3060 Ti", NVIDIA, 8, 32),
            ("NVIDIA GeForce RTX 4060", NVIDIA, 8, 16),
            ("NVIDIA GeForce GTX 1080", NVIDIA, 8, 32),
        ] {
            assert_eq!(of(name, vendor, gb, ram, true), of(name, vendor, gb, ram, false), "{name}");
        }
    }

    /// Series X at 2560x1440 is for cards about as fast as an RTX 4070 or faster.
    #[test]
    fn cards_of_10_to_12_gb_go_by_their_speed_and_the_screen() {
        let of = |name: &str, gb: u64, (width, height): (u32, u32)| {
            let gpu = Gpu { name: name.into(), vendor_id: NVIDIA, dedicated_mb: gb * 1024, ..Gpu::default() };
            let monitor = Some(Monitor { width, height, refresh_hz: 144 });
            let hw = Hardware { gpu: Some(gpu), ram_mb: 32 << 10, hags: Some(true), monitor, ..Hardware::default() };
            let all = base_picks(&recommend(&hw));
            [CONSOLE_ROW, RESOLUTION_ROW, MODE_ROW].map(|row| all.iter().find(|(key, _)| *key == row).unwrap().1)
        };
        let (full_hd, qhd, wide, widest, uhd) = ((1920, 1080), (2560, 1440), (3440, 1440), (5120, 1440), (3840, 2160));
        for (name, gb, screen, size, mode) in [
            ("NVIDIA GeForce RTX 4070", 12, full_hd, "1920x1080", "quality"),
            ("NVIDIA GeForce RTX 4070", 12, qhd, "2560x1440", "balanced"),
            ("NVIDIA GeForce RTX 4070 SUPER", 12, qhd, "2560x1440", "balanced"),
            ("NVIDIA GeForce RTX 5070", 12, wide, "3440x1440", "balanced"),
            ("NVIDIA GeForce RTX 4070 Ti", 12, widest, "5120x1440", "performance"),
            ("NVIDIA GeForce RTX 4070", 12, uhd, "2560x1440", "balanced"),
            // (Windows does not say.)
            ("NVIDIA GeForce RTX 4070", 12, (0, 0), "2560x1440", "balanced"),
            ("NVIDIA GeForce RTX 3080", 10, qhd, "2560x1440", "balanced"),
            ("NVIDIA GeForce RTX 3090", 24, qhd, "2560x1440", "balanced"),
            ("NVIDIA GeForce RTX 3080 Ti", 12, qhd, "2560x1440", "balanced"),
            // The memory, and not the speed.
            ("NVIDIA GeForce RTX 3060", 12, full_hd, "1920x1080", "balanced"),
            ("NVIDIA GeForce RTX 3060", 12, qhd, "1920x1080", "balanced"),
            ("NVIDIA GeForce RTX 3060", 12, uhd, "1920x1080", "balanced"),
            ("NVIDIA GeForce RTX 2080 Ti", 11, qhd, "1920x1080", "balanced"),
            ("NVIDIA GeForce RTX 4080 Laptop GPU", 12, (2560, 1600), "1920x1200", "balanced"),
            ("NVIDIA RTX 3500 Ada Generation Laptop GPU", 12, qhd, "1920x1080", "balanced"),
        ] {
            assert_eq!(of(name, gb, screen), ["series-x", size, mode], "{name}, {screen:?}");
        }
        // A laptop's card of 8 GB is what it was.
        assert_eq!(of("NVIDIA GeForce RTX 4070 Laptop GPU", 8, qhd)[..2], ["series-s", "1920x1080"]);
    }

    /// With 16 GB or more the size goes by the monitor, and what is drawn of it by how fast the card is.
    #[test]
    fn large_cards_go_by_their_speed_and_the_monitor() {
        for name in ["NVIDIA GeForce RTX 5080", "NVIDIA GeForce RTX 4080 SUPER", "NVIDIA GeForce RTX 5070 Ti", "NVIDIA GeForce RTX 4070 Ti SUPER"] {
            assert_eq!(picks(name, NVIDIA, 16, 32, 2160), ["series-x", "3840x2160", "performance", "2x", "full"], "{name}");
            assert_eq!(picks(name, NVIDIA, 16, 32, 1440), ["series-x", "2560x1440", "quality", "2x", "full"], "{name}");
            assert_eq!(picks(name, NVIDIA, 16, 32, 1080), ["series-x", "1920x1080", "native", "2x", "full"], "{name}");
        }
        // As much memory on slower cards: 1080 lines on every screen.
        for name in ["NVIDIA GeForce RTX 4060 Ti", "NVIDIA GeForce RTX 5060 Ti"] {
            for lines in [1080, 1440, 2160] {
                assert_eq!(picks(name, NVIDIA, 16, 32, lines), ["series-x", "1920x1080", "quality", "2x", "full"], "{name} {lines}");
            }
        }
        // Laptops of 12 GB and more are one kind.
        for (name, gb) in [("NVIDIA GeForce RTX 3080 Laptop GPU", 16), ("NVIDIA GeForce RTX 4090 Laptop GPU", 16), ("NVIDIA GeForce RTX 5090 Laptop GPU", 24)] {
            assert_eq!(picks(name, NVIDIA, gb, 32, 1440)[..3], ["series-x", "1920x1080", "balanced"], "{name}");
        }
        // Smaller laptops and PCs with 16 GB of memory are as careful as before.
        for (name, gb, ram) in [("NVIDIA GeForce RTX 4080 Laptop GPU", 8, 32), ("NVIDIA GeForce RTX 4090 Laptop GPU", 16, 16), ("NVIDIA GeForce RTX 5080", 16, 16)] {
            assert_eq!(picks(name, NVIDIA, gb, ram, 2160)[..2], ["series-s", "1920x1080"], "{name}");
        }
        // 5120x2160 has a third more pixels than 4K: 3440x1440 there.
        let gpu = Gpu { name: "NVIDIA GeForce RTX 5080".into(), vendor_id: NVIDIA, dedicated_mb: 16_303, ..Gpu::default() };
        let wide = Hardware { gpu: Some(gpu), ram_mb: 32 << 10, monitor: Some(Monitor { width: 5120, height: 2160, refresh_hz: 165 }), ..Hardware::default() };
        assert!(base_picks(&recommend(&wide)).contains(&(RESOLUTION_ROW, "3440x1440")));
    }

    #[test]
    fn sixty_knows_the_newer_radeons_alone() {
        for (name, pace) in [
            ("AMD Radeon RX 9070 XT", Pace::Fast),
            ("AMD Radeon RX 7900 XTX", Pace::Fast),
            ("AMD Radeon RX 7800 XT", Pace::Middle),
            ("AMD Radeon RX 6950 XT", Pace::Middle),
            ("AMD Radeon RX 6800 XT", Pace::Middle),
            ("AMD Radeon RX 9060 XT", Pace::Slow),
            ("AMD Radeon RX 7600M XT", Pace::Slow),
            ("AMD Radeon RX 6800M", Pace::Slow),
            ("AMD Radeon RX 6600", Pace::Slow),
        ] {
            assert_eq!(radeon_pace(name), Some(pace), "{name}");
        }
        for name in ["AMD Radeon RX 5700 XT", "AMD Radeon RX 580", "AMD Radeon(TM) Graphics", "AMD Radeon 780M Graphics", "AMD Radeon PRO W7900", "AMD Radeon RX", "NVIDIA GeForce RTX 4070", ""] {
            assert_eq!(radeon_pace(name), None, "{name}");
        }
    }

    /// Radeon and Arc cards with 10 GB or more go by how fast they are and by the screen. Generated frames are off on all of them.
    #[test]
    fn a_radeon_gets_the_picture_it_is_fast_enough_for() {
        let (fast, middle, slow) = (["2560x1440", "quality"], ["2560x1440", "balanced"], ["1920x1080", "quality"]);
        for (name, vendor, gb, at_1440) in [
            ("AMD Radeon RX 9070 XT", AMD, 16, fast),
            ("AMD Radeon RX 7900 XTX", AMD, 24, fast),
            ("AMD Radeon RX 7800 XT", AMD, 16, middle),
            ("AMD Radeon RX 6950 XT", AMD, 16, middle),
            ("AMD Radeon RX 6800 XT", AMD, 16, middle),
            ("AMD Radeon RX 6800", AMD, 16, slow),
            ("AMD Radeon RX 9060 XT", AMD, 16, slow),
            ("AMD Radeon RX 6700 XT", AMD, 12, slow),
            ("AMD Radeon PRO W7900", AMD, 48, slow),
            ("Intel(R) Arc(TM) B580 Graphics", INTEL, 12, slow),
            ("Intel(R) Arc(TM) A770 Graphics", INTEL, 16, slow),
        ] {
            assert_eq!(picks(name, vendor, gb, 32, 1440), ["series-x", at_1440[0], at_1440[1], "off", "full"], "{name}");
            assert_eq!(picks(name, vendor, gb, 32, 1080), ["series-x", "1920x1080", "quality", "off", "full"], "{name}");
        }
        // One of 10 GB has less to spare, so its textures lack a level.
        assert_eq!(picks("AMD Radeon RX 6700", AMD, 10, 32, 1440), ["series-x", "1920x1080", "quality", "off", "1 level down"]);
        // A laptop's Radeon does not say so in words.
        for name in ["AMD Radeon RX 6800M", "AMD Radeon RX 6850M XT", "AMD Radeon RX 7900M", "AMD Radeon(TM) RX 6800S"] {
            assert_eq!(picks(name, AMD, 12, 32, 1440)[..2], ["series-s", "1920x1080"], "{name}");
        }
        // A wide screen has a third more pixels.
        let wide = |name: &str| {
            let gpu = Gpu { name: name.into(), vendor_id: AMD, dedicated_mb: 16_304, ..Gpu::default() };
            let monitor = Some(Monitor { width: 3440, height: 1440, refresh_hz: 144 });
            let rec = recommend(&Hardware { gpu: Some(gpu), ram_mb: 32 << 10, monitor, ..Hardware::default() });
            [RESOLUTION_ROW, MODE_ROW].map(|row| base_picks(&rec).into_iter().find(|(key, _)| *key == row).unwrap().1)
        };
        assert_eq!(wide("AMD Radeon RX 9070 XT"), ["3440x1440", "balanced"]);
        assert_eq!(wide("AMD Radeon RX 9060 XT"), ["2560x1080", "balanced"]);
    }

    #[test]
    fn a_large_radeon_is_not_held_to_the_smaller_console() {
        assert_eq!(picks("AMD Radeon RX 9060 XT", AMD, 16, 32, 1440), ["series-x", "1920x1080", "quality", "off", "full"]);
        assert_eq!(picks("AMD Radeon RX 7700 XT", AMD, 12, 32, 1440), ["series-x", "1920x1080", "quality", "off", "full"]);
        assert_eq!(picks("AMD Radeon RX 9070 XT", AMD, 16, 32, 1080), ["series-x", "1920x1080", "quality", "off", "full"]);
        assert_eq!(picks("Intel(R) Arc(TM) B580 Graphics", INTEL, 12, 32, 1440)[0], "series-x");
        // Smaller ones, and PCs with 16 GB, are as careful as before, and so is a card without an upscaler of its own.
        for (name, vendor, gb, ram) in [("AMD Radeon RX 7600", AMD, 8, 32), ("AMD Radeon RX 9070 XT", AMD, 16, 16), ("NVIDIA GeForce GTX 1080 Ti", NVIDIA, 11, 32)] {
            assert_eq!(picks(name, vendor, gb, ram, 1440)[..3], ["series-s", "1920x1080", "quality"], "{name}");
        }
        assert_eq!(picks("NVIDIA GeForce RTX 4070", NVIDIA, 12, 32, 1440), ["series-x", "2560x1440", "balanced", "2x", "full"]);
        let gpu = Gpu { name: "NVIDIA GeForce RTX 4070".into(), vendor_id: NVIDIA, dedicated_mb: 12282, ..Gpu::default() };
        let wide = Hardware { gpu: Some(gpu), ram_mb: 32 << 10, monitor: Some(Monitor { width: 3440, height: 1440, refresh_hz: 144 }), ..Hardware::default() };
        assert!(base_picks(&recommend(&wide)).contains(&(RESOLUTION_ROW, "3440x1440")));
        assert_eq!(picks("NVIDIA GeForce RTX 3080", NVIDIA, 10, 32, 1440), ["series-x", "2560x1440", "balanced", "off", "full"]);
        assert_eq!(picks("NVIDIA GeForce RTX 3090", NVIDIA, 24, 32, 1440), ["series-x", "2560x1440", "balanced", "off", "full"]);
    }

    #[test]
    fn a_small_card_starts_as_the_launcher_starts_it() {
        for name in ["NVIDIA GeForce RTX 5060", "NVIDIA GeForce RTX 4060 Laptop GPU", "NVIDIA GeForce RTX 3070", "NVIDIA GeForce RTX 2070 SUPER"] {
            assert_eq!(picks(name, NVIDIA, 8, 32, 1440), ["series-s", "1920x1080", "balanced", "off", "full"], "{name}");
        }
        // A PC with 16 GB keeps its lighter textures.
        assert_eq!(picks("NVIDIA GeForce RTX 4060", NVIDIA, 8, 16, 1080)[4], "1 level down");
        for name in ["NVIDIA GeForce RTX 2060", "NVIDIA GeForce RTX 3050 6GB Laptop GPU", "NVIDIA GeForce GTX 1660 Ti"] {
            assert_eq!(picks(name, NVIDIA, 6, 32, 1080), ["series-s", "1920x1080", "performance", "off", "1 level down"], "{name}");
        }
        for (budgets, tier) in [([4_900, 5_226, 5_500, 5_732, 6_144], Tier::T0), ([6_600, 6_758, 7_189, 7_420, 8_188], Tier::T1)] {
            assert!(budgets.iter().all(|&mb| Tier::of_budget(mb) == tier), "{tier:?}");
        }
    }

    /// Under a million pixels a smaller picture saves little and shows much.
    #[test]
    fn the_part_that_is_drawn_goes_by_the_card() {
        for (name, gb, ram, want) in [
            ("NVIDIA GeForce RTX 3050 Laptop GPU", 4, 32, "performance"),
            ("NVIDIA GeForce RTX 2060", 6, 32, "performance"),
            ("NVIDIA GeForce RTX 4060", 8, 32, "balanced"),
            ("NVIDIA GeForce RTX 5060 Laptop GPU", 8, 32, "balanced"),
            ("NVIDIA GeForce RTX 4080", 16, 16, "quality"),
            ("NVIDIA GeForce RTX 5080", 16, 32, "native"),
        ] {
            assert_eq!(picks(name, NVIDIA, gb, ram, 1080)[2], want, "{name}");
        }
        assert_eq!(picks("NVIDIA GeForce RTX 4090", NVIDIA, 24, 32, 2160)[1..3], ["3840x2160", "quality"]);
        assert_eq!(picks("NVIDIA GeForce RTX 4090", NVIDIA, 24, 32, 1440)[1..3], ["2560x1440", "native"]);
    }

    /// An RTX 50 of 12 GB or more has rays on by itself: no reason may call them off there.
    #[test]
    fn the_reasons_say_what_the_rays_are() {
        let reasons = |name: &str, gb: u64| {
            let gpu = Gpu { name: name.into(), vendor_id: NVIDIA, dedicated_mb: gb * 1024, ..Gpu::default() };
            recommend(&Hardware { gpu: Some(gpu), ram_mb: 32 << 10, hags: Some(true), ..Hardware::default() }).reasons.join("; ")
        };
        for (name, gb) in [("NVIDIA GeForce RTX 5070", 12), ("NVIDIA GeForce RTX 5080", 16), ("NVIDIA GeForce RTX 5090", 32)] {
            let said = reasons(name, gb);
            assert!(said.contains("it is on with this card") && !said.contains("ray tracing off"), "{name}: {said}");
        }
        for (name, gb) in [("NVIDIA GeForce RTX 4080", 16), ("NVIDIA GeForce RTX 4090", 24)] {
            assert!(reasons(name, gb).contains("it is off with this card"), "{name}");
        }
        assert!(!reasons("NVIDIA GeForce RTX 5060", 8).contains("it is on with this card"));
    }

    /// The frame generation picked for a card on a 1440p screen of `refresh_hz`, and all the reasons.
    fn made_for(name: &str, gb: u64, refresh_hz: u32) -> (&'static str, String) {
        let gpu = Gpu { name: name.into(), vendor_id: NVIDIA, dedicated_mb: gb * 1024, ..Gpu::default() };
        let monitor = Monitor { width: 2560, height: 1440, refresh_hz };
        let rec = recommend(&Hardware { gpu: Some(gpu), ram_mb: 32 << 10, hags: Some(true), monitor: Some(monitor), ..Hardware::default() });
        let made = base_picks(&rec).into_iter().find(|(key, _)| *key == FRAMEGEN_ROW).unwrap().1;
        (made, rec.reasons.join("; "))
    }

    #[test]
    fn a_slow_screen_gets_no_generated_frames() {
        for (hz, want) in [(50, "off"), (59, "off"), (60, "off"), (75, "off"), (89, "2x"), (90, "2x"), (120, "2x"), (240, "2x"), (0, "2x"), (1, "2x")] {
            assert_eq!(made_for("NVIDIA GeForce RTX 4070", 12, hz).0, want, "{hz} Hz");
        }
        assert!(made_for("NVIDIA GeForce RTX 4070", 12, 60).1.contains("own frames to 30"));
        assert!(made_for("NVIDIA GeForce RTX 4070", 12, 75).1.contains("own frames to 37"));
        // What had none keeps none on a fast screen.
        assert_eq!([("NVIDIA GeForce RTX 5060", 8), ("NVIDIA GeForce RTX 3080", 10)].map(|(name, gb)| made_for(name, gb, 144).0), ["off"; 2]);
    }

    #[test]
    fn the_reasons_say_what_the_rays_and_the_cap_are() {
        for (name, gb) in [("NVIDIA GeForce RTX 5080", 16), ("NVIDIA GeForce RTX 5070", 12)] {
            let on = made_for(name, gb, 144).1;
            assert!(on.contains("it is on with this card") && !on.contains("no frame cap"), "{on}");
        }
        assert!(!made_for("NVIDIA GeForce RTX 5060", 8, 144).1.contains("it is on with this card"));
        let off = made_for("NVIDIA GeForce RTX 4080", 16, 144).1;
        assert!(off.contains("it is off with this card"), "{off}");
    }
}
