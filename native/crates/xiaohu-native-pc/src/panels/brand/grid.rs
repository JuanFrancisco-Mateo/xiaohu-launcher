//! Boxes of rows on a grid of letters that are all as wide as each other: the fps line and the panel of figures. From Classic's `overlay.rs`; the
//! places of the letters, the heights of the rows and the colours are the same to the texel.
use super::canvas::{Canvas, Picture};
use super::{font, ink};

/// What a word is, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::panels) enum Tone {
    Heading,
    Text,
    Dim,
    Value,
    Warn,
    Rgb([u8; 3]),
}

/// What a row is: how high, and what is drawn in it besides its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::panels) enum Band {
    Plain,
    /// The name of a part, with an orange line on its left and one under it.
    Section,
    /// The fps line.
    Pill,
    /// A box around what is wrong.
    Notice,
    Rule,
    /// Bars side by side, the oldest first and the newest against the right edge: how high (255: all of it) and in which colour.
    Bars(Vec<(u8, Tone)>),
    /// Two rows high: the first words are twice as large, the others stand on their line.
    Head,
    /// A thin bar, so many texels high before scaling: parts of so many 65,535ths of it, and a light mark.
    Meter { parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8 },
}

/// Words from a column of the grid on.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::panels) struct Span {
    pub(in crate::panels) column: u16,
    pub(in crate::panels) text: String,
    pub(in crate::panels) tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::panels) struct Row {
    pub(in crate::panels) band: Band,
    pub(in crate::panels) spans: Vec<Span>,
}

/// Rows on a grid so many letters wide.
#[derive(Debug, Clone, Default, PartialEq)]
pub(in crate::panels) struct Panel {
    pub(in crate::panels) columns: u16,
    pub(in crate::panels) rows: Vec<Row>,
}

/// A place of the grid, and the rows' heights, before scaling.
const CELL_W: u32 = 12;
const GLYPH_H: u32 = 18;
const SECTION_H: u32 = 24;
const PILL_H: u32 = 30;
const NOTICE_H: u32 = 24;
const RULE_H: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    scale: f32,
    margin: u32,
    row: u32,
    pill: bool,
}

impl Look {
    fn of(panel: &Panel, scale: f32) -> Look {
        let pill = panel.rows.iter().any(|r| r.band == Band::Pill);
        if pill { Look { scale, margin: 12, row: PILL_H, pill } } else { Look { scale, margin: 14, row: 22, pill } }
    }

    fn px(&self, v: u32) -> u32 {
        (v as f32 * self.scale).round() as u32
    }

    /// How far from the picture's edges, before scaling.
    fn inset(&self) -> u32 {
        if self.pill { 12 } else { 16 }
    }
}

fn tone(t: Tone) -> [u8; 3] {
    match t {
        Tone::Heading => ink::WHITE,
        Tone::Text => ink::TEXT,
        Tone::Dim => ink::QUIET,
        Tone::Value => ink::VALUE,
        Tone::Warn => ink::WARN,
        Tone::Rgb(colour) => colour,
    }
}

fn is_bold(t: Tone, band: &Band) -> bool {
    matches!(t, Tone::Heading | Tone::Value) || matches!(band, Band::Section | Band::Pill | Band::Head)
}

fn row_height(band: &Band, look: &Look) -> u32 {
    match band {
        Band::Section => SECTION_H,
        Band::Pill => PILL_H,
        Band::Notice => NOTICE_H,
        Band::Rule => RULE_H,
        Band::Bars(_) | Band::Head => 2 * look.row,
        Band::Meter { thick, .. } => u32::from(*thick) + 3,
        Band::Plain => look.row,
    }
}

fn size(panel: &Panel, look: &Look) -> (u32, u32) {
    let rows = panel.rows.iter().map(|r| row_height(&r.band, look)).sum::<u32>();
    let across = 2 * look.margin + u32::from(panel.columns) * CELL_W;
    // (The fps line: the orange line on its left, and no room above and below.)
    if look.pill { (4 + across, rows.max(PILL_H)) } else { (across, 2 * look.margin + rows) }
}

/// The scale at which it fits into a picture of this size, `wanted` or in eighths less, and how far from the edges it lies then. If it does not fit at
/// the smallest, its lowest rows go.
pub(in crate::panels) fn fit(panel: &mut Panel, wanted: f32, bounds: [u32; 2]) -> Option<(f32, u32)> {
    const SMALLEST: f32 = 0.5;
    loop {
        let mut look = Look::of(panel, wanted.max(SMALLEST));
        let (w, h) = size(panel, &look);
        while look.scale >= SMALLEST {
            let pad = look.px(look.inset());
            if look.px(w) + 2 * pad <= bounds[0] && look.px(h) + 2 * pad <= bounds[1] {
                return Some((look.scale, pad));
            }
            look.scale -= 0.125;
        }
        if panel.rows.len() < 2 {
            return None;
        }
        panel.rows.pop();
    }
}

/// It as a picture; `ground`: how much what is behind its words covers (0 to 1).
pub(in crate::panels) fn raster(panel: &Panel, scale: f32, ground: f32) -> Picture {
    let look = Look::of(panel, scale);
    let (w, h) = size(panel, &look);
    let px = |v: u32| look.px(v);
    let (width, height) = (px(w).max(1), px(h).max(1));
    let one = px(1).max(1) as i32;
    let mut pixels = vec![ink::GROUND; (width * height) as usize];
    let mut c = Canvas {
        pixels: &mut pixels,
        width: width as i32,
        height: height as i32,
    };

    if look.pill {
        c.draw_pill_backdrop(look.scale);
    } else {
        c.draw_card_backdrop(look.scale);
    }
    if ground < 1.0 {
        let covers = (ground.clamp(0.0, 1.0) * 255.0).round() as u8;
        // (The orange line on the left stays.)
        let bar = (3.0 * look.scale).round().max(2.0) as usize;
        for row in c.pixels.chunks_exact_mut(width as usize) {
            row.iter_mut().skip(bar).for_each(|texel| texel[3] = covers);
        }
    }

    let content_x0 = look.margin + if look.pill { 4 } else { 0 };

    let mut y = if look.pill { 0 } else { look.margin };
    // Deferred text draws: (column, top_logical, big, text, rgb, bold)
    let mut texts: Vec<(u32, u32, u32, &str, [u8; 3], bool)> = Vec::new();

    for row in &panel.rows {
        let rh = row_height(&row.band, &look);
        let (y0, y1) = (px(y) as i32, px(y + rh) as i32);

        match &row.band {
            Band::Section => {
                let lx = px(content_x0) as i32;
                let rx = width as i32 - px(look.margin) as i32;
                let bar_w = (3.0 * look.scale).round().max(2.0) as i32;
                c.fill_rect(lx, y0 + px(5) as i32, lx + bar_w, y1 - px(5) as i32, ink::AMBER);
                c.fill_rect(lx, y1 - one, rx, y1, ink::RULE_AMBER);
            }
            Band::Pill => {
                // Vertical separator before `FG:` if present.
                for span in &row.spans {
                    if span.text.starts_with("FG:") && span.column >= 2 {
                        let sep_x = px(content_x0 + u32::from(span.column) * CELL_W - CELL_W / 2) as i32;
                        let pad = px(6) as i32;
                        c.fill_rect(sep_x, y0 + pad, sep_x + one, (y1 - pad).max(y0 + pad + 1), ink::SEPARATOR);
                    }
                }
            }
            Band::Notice => {
                let lx = px(look.margin / 2) as f32;
                let rx = width as f32 - px(look.margin / 2) as f32;
                c.round_rect(
                    lx,
                    (y0 + one) as f32,
                    rx,
                    (y1 - one) as f32,
                    5.5 * look.scale,
                    ink::INFO_AMBER,
                    (1.0 * look.scale).max(1.0),
                    ink::PICKED_EDGE,
                );
            }
            Band::Rule => {
                let line = px(y + rh / 2) as i32;
                let lx = px(look.margin) as i32;
                let rx = width as i32 - px(look.margin) as i32;
                c.fill_rect(lx, line, rx, line + one, ink::RULE);
            }
            Band::Bars(bars) => {
                let (left, right) = (content_x0, w - look.margin);
                let base = y + rh - 1;
                c.fill_rect(px(left) as i32, px(base) as i32, px(right) as i32, y1, ink::RULE);
                let shown = bars.len().min(((right - left) / 3) as usize);
                let mut x = right - shown as u32 * 3;
                for &(tall, tone_of) in &bars[bars.len() - shown..] {
                    let bar = (u32::from(tall) * (rh - 2) / 255).max(u32::from(tall > 0));
                    let rgb = tone(tone_of);
                    c.fill_rect(
                        px(x) as i32,
                        px(base - bar) as i32,
                        px(x + 2) as i32,
                        px(base) as i32,
                        [rgb[0], rgb[1], rgb[2], 255],
                    );
                    x += 3;
                }
                y += rh;
                continue;
            }
            Band::Meter { parts, mark, thick } => {
                let (left, right) = (px(content_x0) as i32, px(w - look.margin) as i32);
                let (mtop, mbot) = (px(y + 1) as i32, px(y + 1 + u32::from(*thick)) as i32);
                let mbot = mbot.max(mtop + 1);
                c.fill_rect(left, mtop, right, mbot, ink::RULE);
                let span_w = (right - left).max(1) as u64;
                let along = |at: u64| left + (at * span_w / u64::from(u16::MAX)) as i32;
                let mut at = 0u64;
                for &(len, colour) in parts {
                    let next = (at + u64::from(len)).min(u64::from(u16::MAX));
                    c.fill_rect(along(at), mtop, along(next), mbot, [colour[0], colour[1], colour[2], 255]);
                    at = next;
                }
                if let Some(mark) = mark {
                    let x = along(u64::from(*mark)).min(right - one);
                    c.fill_rect(x, y0, x + one, y1, ink::MARK);
                }
                y += rh;
                continue;
            }
            Band::Plain | Band::Head => {}
        }

        let head = row.band == Band::Head;
        let first = y + rh.saturating_sub(GLYPH_H * if head { 2 } else { 1 }) / 2;
        for (n, span) in row.spans.iter().enumerate() {
            let (big, at) = match (head, n) {
                (true, 0) => (2, first),
                (true, _) => (1, first + 14),
                (false, _) => (1, first),
            };
            let bold = is_bold(span.tone, &row.band);
            texts.push((u32::from(span.column), at, big, span.text.as_str(), tone(span.tone), bold));
        }
        y += rh;
    }

    let is_zh_tw = xiaohu_native_core::i18n::language() == "zh-TW";
    // (What hangs below the line needs room above the next row; the letters have some to spare over them. The fps line has none below its figures.)
    let raise = if look.pill { 0 } else { font::rasterize('p', px(CELL_W).max(1), px(GLYPH_H).max(1), false, false).map_or(0, |(_, rows)| (rows - px(GLYPH_H).max(1)).div_ceil(2)) };
    for (column, top_y, big, text, colour, bold) in texts {
        let mut col = column;
        for ch in text.chars() {
            let cw = xiaohu_native_core::i18n::char_width(ch) as u32 * big;
            if col + cw > u32::from(panel.columns) {
                break;
            }
            if ch == ' ' {
                col += cw;
                continue;
            }
            let left = content_x0 + col * CELL_W;
            let x0 = px(left);
            let y0 = px(top_y).saturating_sub(raise);
            let cell_w_px = px(cw * CELL_W).max(1);
            let cell_h_px = px(GLYPH_H * big).max(1);

            let mask = if ch.is_ascii() {
                font::rasterize(ch, cell_w_px, cell_h_px, false, bold)
            } else {
                font::rasterize(ch, cell_w_px, cell_h_px, is_zh_tw, false)
            };

            if let Some((mask, rows)) = mask {
                let x1 = (x0 + cell_w_px).min(width);
                let y1 = (y0 + rows).min(height);
                for py in y0..y1 {
                    let my = (py - y0) as usize;
                    for px_i in x0..x1 {
                        let mx = (px_i - x0) as usize;
                        let alpha = mask[my * cell_w_px as usize + mx];
                        if alpha > 0 {
                            c.blend_px(px_i as i32, py as i32, [colour[0], colour[1], colour[2], alpha]);
                        }
                    }
                }
            }
            col += cw;
        }
    }

    Picture {
        width,
        height,
        pixels,
    }
}
