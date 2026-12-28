//! Drawing in units: words, boxes, lines and signs at places that are scaled as a whole. (The menu and the engine's windows are laid out with it.)
use super::canvas::*;
use super::font::{Weight, measure_proportional};
use super::{Picture, ink, traditional};

/// What draws, in units from the box's upper left corner.
pub(in crate::panels) struct Pen<'a> {
    pub(in crate::panels) c: Canvas<'a>,
    pub(in crate::panels) k: f32,
    /// Room around the box, in units.
    pub(in crate::panels) halo: f32,
    /// How much larger than usual the player wants the words.
    pub(in crate::panels) text: f32,
    pub(in crate::panels) cjk: bool,
}

pub(in crate::panels) type Rgb = [u8; 3];
pub(in crate::panels) type Ink = [u8; 4];
pub(in crate::panels) const NONE: Ink = [0; 4];

pub(in crate::panels) const fn solid([r, g, b]: Rgb) -> Ink {
    [r, g, b, 255]
}

impl Pen<'_> {
    pub(in crate::panels) fn at(&self, n: f32) -> f32 {
        (n + self.halo) * self.k
    }

    pub(in crate::panels) fn whole(&self, n: f32) -> i32 {
        self.at(n).round() as i32
    }

    pub(in crate::panels) fn letters(&self, size: f32) -> u32 {
        (size * self.text * self.k).round().max(8.0) as u32
    }

    /// The thinnest line.
    pub(in crate::panels) fn hair(&self) -> i32 {
        self.k.round().max(1.0) as i32
    }

    pub(in crate::panels) fn wide(&self, text: &str, size: f32, weight: Weight) -> f32 {
        measure_proportional(text, self.letters(size), weight, 0, self.cjk).0 as f32 / self.k
    }

    /// Words with their middle at `y`, no farther than `end`; how wide they are.
    pub(in crate::panels) fn words(&mut self, x: f32, y: f32, text: &str, size: f32, weight: Weight, colour: Rgb, end: f32) -> f32 {
        let (left, middle, letters, end) = (self.whole(x), self.at(y), self.letters(size), self.whole(end));
        draw_text_centered_y(&mut self.c, left, middle, text, letters, weight, 0, self.cjk, colour, Some(end)) as f32 / self.k
    }

    /// ... with their right end at `x`.
    pub(in crate::panels) fn words_to(&mut self, x: f32, y: f32, text: &str, size: f32, weight: Weight, colour: Rgb) -> f32 {
        let wide = self.wide(text, size, weight);
        self.words(x - wide, y, text, size, weight, colour, x + 2.0);
        wide
    }

    pub(in crate::panels) fn middle(&mut self, [x0, x1]: [f32; 2], y: f32, text: &str, size: f32, weight: Weight, colour: Rgb) {
        let wide = self.wide(text, size, weight).min(x1 - x0 - 8.0);
        self.words((x0 + x1 - wide) / 2.0, y, text, size, weight, colour, x1 - 3.0);
    }

    pub(in crate::panels) fn round(&mut self, [x0, y0, x1, y1]: [f32; 4], r: f32, fill: Ink, line: f32, edge: Ink) {
        let (a, b, c, d) = (self.at(x0), self.at(y0), self.at(x1), self.at(y1));
        let line = if line > 0.0 { (line * self.k).max(1.0) } else { 0.0 };
        self.c.round_rect(a, b, c, d, r * self.k, fill, line, edge);
    }

    pub(in crate::panels) fn across(&mut self, [x0, y0, x1, y1]: [f32; 4], r: f32, from: Ink, to: Ink, line: f32, edge: Ink) {
        let (a, b, c, d) = (self.at(x0), self.at(y0), self.at(x1), self.at(y1));
        self.c.round_rect_hgrad(a, b, c, d, r * self.k, from, to, (line * self.k).max(1.0), edge);
    }

    /// A line across, as thin as there is.
    pub(in crate::panels) fn rule(&mut self, [x0, x1]: [f32; 2], y: f32, colour: Ink) {
        let (a, b, top, hair) = (self.whole(x0), self.whole(x1), self.whole(y), self.hair());
        self.c.fill_rect(a, top, b, top + hair, colour);
    }

    pub(in crate::panels) fn sign(&mut self, icon: MenuIcon, x: f32, y: f32, r: f32, colour: Ink) {
        let (x, y, k) = (self.at(x), self.at(y), self.k);
        draw_icon(&mut self.c, icon, x, y, r * k, k, colour);
    }

    pub(in crate::panels) fn chevron(&mut self, way: fn(&mut Canvas<'_>, f32, f32, f32, f32, Ink), x: f32, y: f32, r: f32, colour: Ink) {
        let (x, y, k) = (self.at(x), self.at(y), self.k);
        way(&mut self.c, x, y, r * k, k, colour);
    }

    /// A box in the texels of the picture, for the mouse.
    pub(in crate::panels) fn place(&self, [x0, y0, x1, y1]: [f32; 4]) -> [u32; 4] {
        [x0, y0, x1, y1].map(|n| self.at(n).round().max(0.0) as u32)
    }

    /// `text` in lines no wider than `room`, so many at the most.
    pub(in crate::panels) fn lines(&self, text: &str, size: f32, room: f32, most: usize) -> Vec<String> {
        wrap_proportional(text, (room * self.k).max(16.0) as u32, self.letters(size), Weight::Regular, self.cjk, most)
    }
}

/// A window's picture so many units large, at `k` texels a unit, on the ground of the menu; the rest by `draw`.
pub(in crate::panels) fn boxed(size: [f32; 2], k: f32, draw: impl FnOnce(&mut Pen)) -> Picture {
    made(size, k, |p| {
        let [x, y] = [p.c.width, p.c.height].map(|n| n as f32);
        draw_menu_shell(&mut p.c, 0.0, 0.0, x, y, 11.0 * k, k);
        // (Over whatever there is: nothing shines through.)
        p.c.pixels.iter_mut().filter(|t| t[3] == ink::SHELL[3]).for_each(|t| t[3] = 255);
        draw(p);
    })
}

/// ... on the ground of the notices, with the orange line on its left.
pub(in crate::panels) fn card(size: [f32; 2], k: f32, draw: impl FnOnce(&mut Pen)) -> Picture {
    made(size, k, |p| {
        p.c.draw_pill_backdrop(k);
        draw(p);
    })
}

fn made(size: [f32; 2], k: f32, draw: impl FnOnce(&mut Pen)) -> Picture {
    let [width, height] = size.map(|n| (n * k).round().max(1.0) as u32);
    let mut pixels = vec![[0u8; 4]; (width * height) as usize];
    let c = Canvas { pixels: &mut pixels, width: width as i32, height: height as i32 };
    draw(&mut Pen { c, k, halo: 0.0, text: 1.0, cjk: traditional() });
    Picture { width, height, pixels }
}
