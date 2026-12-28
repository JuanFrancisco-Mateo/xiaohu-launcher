//! How everything looks that the engine itself draws: the one place for it. The colours are in [`ink`]; the letters, the sizes, the distances and the
//! name are here; what draws with them is beside it. All of it is Classic's look, to the texel where Classic has the same thing
//! (`crates/xiaohu-gpu/src/overlay`), so that nobody sees by it which of the two engines runs.
//!
//! Every box is drawn into ordinary memory on the panels' own thread, and only when it says something new. The renderer lays it over the picture, with
//! HDR as white as the desktop is.
pub(in crate::panels) mod canvas;
pub(in crate::panels) mod cards;
pub(in crate::panels) mod font;
pub(in crate::panels) mod grid;
pub(in crate::panels) mod ink;
pub(in crate::panels) mod pen;
pub(in crate::panels) mod tabs;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub(in crate::panels) use canvas::Picture;

/// The program's name, as windows and boxes have it.
pub(crate) const NAME: &str = "Xiaohu";
/// ... and as the menu's head has it.
pub(in crate::panels) const HEAD: &str = "XIAOHU";
/// The version of both engines: they are given out together.
const VERSION: &str = include_str!("../../../../../../VERSION");

/// "v3.11.0".
pub(in crate::panels) fn version() -> &'static str {
    static TAG: OnceLock<String> = OnceLock::new();
    TAG.get_or_init(|| format!("v{}", VERSION.trim()))
}

/// What stands in the title of the game's window: "Xiaohu v3.11.0".
pub(crate) fn title() -> &'static str {
    static TITLE: OnceLock<String> = OnceLock::new();
    TITLE.get_or_init(|| format!("{NAME} {}", version()))
}

// ---- Letters -----------------------------------------------------------------------------------------------------------------------------

// Windows' own fonts, asked for by name on the player's PC: the first of each that is there. No font is given out with the program.
/// Words.
pub(in crate::panels) const LETTERS: [&str; 3] = ["Segoe UI", "Tahoma", "Arial"];
pub(in crate::panels) const LETTERS_STRONG: [&str; 3] = ["Segoe UI Semibold", "Segoe UI", "Tahoma"];
/// Figures: every letter as wide as the other.
pub(in crate::panels) const FIXED: [&str; 4] = ["Cascadia Mono", "Consolas", "Segoe UI", "Tahoma"];
pub(in crate::panels) const SIMPLIFIED: [&str; 3] = ["Microsoft YaHei UI", "Microsoft YaHei", "SimHei"];
pub(in crate::panels) const TRADITIONAL: [&str; 3] = ["Microsoft JhengHei UI", "Microsoft JhengHei", "Microsoft YaHei UI"];

/// Chinese is written with the traditional characters.
pub(in crate::panels) fn traditional() -> bool {
    xiaohu_native_core::i18n::language() == "zh-TW"
}

// ---- Sizes and places --------------------------------------------------------------------------------------------------------------------

/// The menu before scaling, and the room around it for its shadow.
pub(in crate::panels) const MENU: [f32; 2] = [1120.0, 826.0];
pub(in crate::panels) const HALO: f32 = 10.0;

/// The scale of the menu, the notices and the trophies on a picture of this size: one at 1080 lines, and never larger than the menu fits.
pub(in crate::panels) fn menu_scale(width: u32, height: u32) -> f32 {
    if width == 0 || height == 0 {
        return 1.0;
    }
    let (w, h) = (width as f32, height as f32);
    let [across, down] = MENU.map(|n| n + 2.0 * HALO);
    let base = if height <= 800 { h * 0.90 / down } else { h / 1080.0 };
    base.min(w * 0.94 / across).min(h * 0.94 / down).clamp(0.45, 3.0)
}

/// The scale of the fps line and the panel of figures: three quarters on a screen that shows everything as large as it is, in eighths. `buffers`: how
/// high the window's pictures are; `window`: its dots an inch, and how high it is inside.
pub(in crate::panels) fn corner_scale(buffers: u32, window: Option<(u32, u32)>) -> f32 {
    const USUAL: f32 = 0.75;
    let (dpi, inside) = window.unwrap_or((96, buffers));
    let stretch = if inside > 0 { buffers as f32 / inside as f32 } else { 1.0 };
    ((dpi as f32 / 96.0 * USUAL * stretch * 8.0).round() / 8.0).clamp(0.5, 4.0)
}

/// Where the game's picture lies in the window's: its upper left corner and its size, sixteen bits each (nought: it is all of it).
static LIES: AtomicU64 = AtomicU64::new(0);

/// The renderer says so with every picture. (There may be black beside it, and nothing of ours is to lie there.)
pub(crate) fn picture_lies(at: [u32; 2], size: [u32; 2]) {
    let packed = [at[0], at[1], size[0], size[1]].into_iter().fold(0, |all, n| all << 16 | u64::from(n.min(0xffff)));
    if LIES.load(Relaxed) != packed {
        LIES.store(packed, Relaxed);
    }
}

/// Left, top, width and height of the game's picture in one of this size.
pub(in crate::panels) fn bounds(whole: [u32; 2]) -> [u32; 4] {
    lies_in(LIES.load(Relaxed), whole)
}

fn lies_in(packed: u64, whole: [u32; 2]) -> [u32; 4] {
    let [x, y, w, h] = [48, 32, 16, 0].map(|by| (packed >> by) as u32 & 0xffff);
    if w == 0 || h == 0 || x + w > whole[0] || y + h > whole[1] { [0, 0, whole[0], whole[1]] } else { [x, y, w, h] }
}

/// Where a box of this size lies in a corner of the game's picture: on its right side, at its bottom; so far from the edges.
pub(in crate::panels) fn in_corner([x, y, w, h]: [u32; 4], size: [u32; 2], inset: u32, [right, bottom]: [bool; 2]) -> [u32; 2] {
    let along = |from: u32, room: u32, of: u32, far: bool| {
        let free = room.saturating_sub(of);
        from + if far { free.saturating_sub(inset) } else { inset.min(free) }
    };
    [along(x, w, size[0], right), along(y, h, size[1], bottom)]
}

/// ... and a notice: in the middle of the top, below what is `there` in its way (left, top, width, height).
pub(in crate::panels) fn at_top([x, y, w, h]: [u32; 4], size: [u32; 2], inset: u32, there: &[[u32; 4]]) -> [u32; 2] {
    let left = x + w.saturating_sub(size[0]) / 2;
    let gap = inset.max(8);
    let in_the_way = there.iter().filter(|&&[ox, _, ow, _]| ox < left + size[0] + gap && ox + ow + gap > left);
    // (What lies at the bottom of the picture is in nobody's way up here.)
    let top = in_the_way.filter(|&&[_, oy, ..]| oy < y + h / 2).map(|&[_, oy, _, oh]| oy + oh + gap).fold(y + inset, u32::max);
    [left, top.min(y + h.saturating_sub(size[1] + inset))]
}

#[cfg(test)]
mod tests;
