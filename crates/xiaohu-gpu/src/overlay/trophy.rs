//! The notice of a trophy won (`xiaohu_hle::trophies`): a small card in the
//! look of the corner's readings, with a cup drawn here by its outline.
//!
//! It is opaque like those, so it goes into the frame as they do, with one
//! `CopyTextureRegion`: no pipeline, no descriptor, no shader of its own, in
//! whatever format the back buffer has and in the generated frames too. It
//! does not move: it is drawn once for the seconds it is there, and that on the
//! thread that wants it shown ([`super::show_trophy`]), not on the one that
//! presents.

use std::sync::atomic::{AtomicU8, Ordering};

use super::font::{self, Weight};
use super::menu_ui::{draw_text_centered_y, menu_scale, wrap_proportional};
use super::{Canvas, Picture, lerp_u8};

/// What the cup is made of: by what a trophy is worth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Metal {
    Bronze,
    Silver,
    Gold,
}

/// What the notice says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trophy {
    /// "Trophy unlocked".
    pub heading: String,
    pub name: String,
    /// What it was won for; may be empty.
    pub about: String,
    pub metal: Metal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Size {
    Small,
    #[default]
    Normal,
    Large,
}

impl Size {
    fn factor(self) -> f32 {
        match self {
            Size::Small => 0.8,
            Size::Normal => 1.0,
            Size::Large => 1.3,
        }
    }
}

/// Where the notice lies. None of these reaches the lower third of the
/// picture: there are the title's subtitles and its small map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Spot {
    #[default]
    Top = 0,
    TopLeft = 1,
    TopRight = 2,
    Left = 3,
    Right = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Look {
    pub size: Size,
    pub spot: Spot,
}

/// The place of the notice shown last: the player's choice, the same all run.
static SPOT: AtomicU8 = AtomicU8::new(0);

pub(super) fn keep_spot(spot: Spot) {
    SPOT.store(spot as u8, Ordering::Relaxed);
}

pub(super) fn spot() -> Spot {
    match SPOT.load(Ordering::Relaxed) {
        1 => Spot::TopLeft,
        2 => Spot::TopRight,
        3 => Spot::Left,
        4 => Spot::Right,
        _ => Spot::Top,
    }
}

/// Left, top, width, height.
type Rect = (u32, u32, u32, u32);

/// Where a card of `w` x `h` lies in the picture `bounds`, `inset` from its
/// edges: beside what is `occupied` already (the readings, a notice), below it.
/// Where that would lead down to the subtitles, it lies over it instead.
pub(super) fn at(
    spot: Spot,
    bounds: Rect,
    (w, h): (u32, u32),
    inset: u32,
    occupied: &[Rect],
) -> (u32, u32) {
    let (bx, by, bw, bh) = bounds;
    let x = match spot {
        Spot::TopLeft | Spot::Left => bx + inset,
        Spot::Top => bx + bw.saturating_sub(w) / 2,
        Spot::TopRight | Spot::Right => bx + bw.saturating_sub(w + inset),
    };
    let start = match spot {
        // Its middle a little above the picture's.
        Spot::Left | Spot::Right => by + (bh * 2 / 5).saturating_sub(h / 2),
        _ => by + inset,
    };
    let gap = inset.max(8);
    let mut y = start;
    // Each step leads below one more of them, so there are no more steps than panels.
    for _ in occupied {
        let in_the_way = occupied.iter().find(|&&(ox, oy, ow, oh)| {
            ox < x + w + gap && ox + ow + gap > x && oy < y + h + gap && oy + oh + gap > y
        });
        let Some(&(_, oy, _, oh)) = in_the_way else {
            break;
        };
        y = oy + oh + gap;
    }
    if y + h > by + bh * 2 / 3 {
        (x, start)
    } else {
        (x, y)
    }
}

/// How far from the picture's edge, in pixels.
pub(super) fn inset(back_w: u32, back_h: u32) -> u32 {
    (18.0 * menu_scale(back_w, back_h)).round().max(8.0) as u32
}

/// Lengths before scaling.
const CUP_MIDDLE: f32 = 38.0;
const CUP_HALF: f32 = 20.0;
const TEXT_LEFT: f32 = 72.0;
const PAD_RIGHT: f32 = 18.0;
const HEADING_PX: f32 = 12.5;
const NAME_PX: f32 = 18.0;
const ABOUT_PX: f32 = 13.5;
/// From one middle of a line to the next, and from the edge to the first.
const EDGE: f32 = 18.0;
const TO_NAME: f32 = 20.0;
const TO_ABOUT: f32 = 21.0;
const TO_SECOND: f32 = 16.5;
const LEAST_W: f32 = 260.0;
const MOST_W: f32 = 470.0;

/// Draws the card for a picture of this size.
pub(super) fn raster(trophy: &Trophy, size: Size, back_w: u32, back_h: u32) -> Picture {
    let s = menu_scale(back_w, back_h) * size.factor();
    let traditional_cjk = xiaohu_core::i18n::language() == "zh-TW";
    let px = |v: f32| (v * s).round().max(8.0) as u32;
    let (heading_px, name_px, about_px) = (px(HEADING_PX), px(NAME_PX), px(ABOUT_PX));
    let wide = |text: &str, px: u32, weight| {
        if text.is_empty() {
            0
        } else {
            font::measure_proportional(text, px, weight, 0, traditional_cjk).0
        }
    };

    let most_w = (MOST_W * s).min(back_w as f32 * 0.6);
    let most_text = (most_w - (TEXT_LEFT + PAD_RIGHT) * s).max(60.0).floor() as u32;
    let about = if trophy.about.is_empty() {
        Vec::new()
    } else {
        wrap_proportional(
            &trophy.about,
            most_text,
            about_px,
            Weight::Regular,
            traditional_cjk,
            2,
        )
    };
    let widest = about
        .iter()
        .map(|line| wide(line, about_px, Weight::Regular))
        .chain([
            wide(&trophy.heading, heading_px, Weight::Bold),
            wide(&trophy.name, name_px, Weight::Bold),
        ])
        .max()
        .unwrap_or(0)
        .min(most_text);
    let width = ((TEXT_LEFT + PAD_RIGHT) * s + widest as f32 + 2.0)
        .max((LEAST_W * s).min(most_w))
        .ceil() as u32;
    let below_name = match about.len() {
        0 => 0.0,
        n => TO_ABOUT + TO_SECOND * (n - 1) as f32,
    };
    let height = ((2.0 * EDGE + TO_NAME + below_name) * s).ceil().max(1.0) as u32;

    let mut pixels = vec![[14u8, 18, 26, 255]; (width * height) as usize];
    let mut c = Canvas {
        pixels: &mut pixels,
        width: width as i32,
        height: height as i32,
    };
    c.draw_pill_backdrop(s);
    draw_cup(
        &mut c,
        CUP_MIDDLE * s,
        height as f32 * 0.5,
        CUP_HALF * s,
        trophy.metal,
    );

    let x = (TEXT_LEFT * s).round() as i32;
    let clip = Some((width as f32 - PAD_RIGHT * s + 2.0).round() as i32);
    let mut line = |middle: f32, text: &str, px: u32, weight, rgb| {
        draw_text_centered_y(
            &mut c,
            x,
            middle * s,
            text,
            px,
            weight,
            0,
            traditional_cjk,
            rgb,
            clip,
        );
    };
    line(
        EDGE,
        &trophy.heading,
        heading_px,
        Weight::Bold,
        [255, 204, 78],
    );
    line(
        EDGE + TO_NAME,
        &trophy.name,
        name_px,
        Weight::Bold,
        [248, 250, 254],
    );
    for (i, text) in about.iter().enumerate() {
        let middle = EDGE + TO_NAME + TO_ABOUT + TO_SECOND * i as f32;
        line(middle, text, about_px, Weight::Regular, [176, 188, 208]);
    }

    Picture {
        width,
        height,
        pixels,
        alpha_blend: false,
    }
}

/// Whether the cup covers this point: `x` and `y` from its middle, `y` down,
/// and it reaches from -1 to 1 each way.
fn cup_covers(x: f32, y: f32) -> bool {
    let side = x.abs();
    // The rim, the bowl that closes towards the stem, the stem and the two steps of the foot.
    if (-0.92..-0.78).contains(&y) {
        return side < 0.64;
    }
    if (-0.78..0.24).contains(&y) {
        let down = (y + 0.78) / 1.02;
        if side < 0.56 * (1.0 - down * down * down).sqrt() {
            return true;
        }
    }
    if (0.14..0.56).contains(&y) && side < 0.09 {
        return true;
    }
    if (0.52..0.68).contains(&y) && side < 0.30 {
        return true;
    }
    if (0.68..0.90).contains(&y) && side < 0.48 {
        return true;
    }
    // A handle on each side.
    let far = ((side - 0.58).powi(2) + (y + 0.38).powi(2)).sqrt();
    side > 0.40 && (0.20..0.33).contains(&far)
}

/// The metal's light and dark side, and its gleam.
fn colours(metal: Metal) -> [[u8; 3]; 3] {
    match metal {
        Metal::Bronze => [[232, 162, 104], [150, 86, 44], [255, 214, 176]],
        Metal::Silver => [[232, 238, 247], [136, 149, 173], [255, 255, 255]],
        Metal::Gold => [[255, 214, 92], [222, 142, 18], [255, 244, 196]],
    }
}

/// The cup around `(cx, cy)`, `r` pixels from its middle to its edge.
fn draw_cup(c: &mut Canvas<'_>, cx: f32, cy: f32, r: f32, metal: Metal) {
    /// Points looked at in a pixel, each way.
    const FINE: i32 = 4;
    let [light, dark, gleam] = colours(metal);
    if metal == Metal::Gold {
        c.glow_dot(cx, cy - 0.2 * r, 0.3 * r, 0.9 * r, [255, 196, 64, 70]);
    }
    let from = |middle: f32| (middle - r).floor() as i32;
    let to = |middle: f32| (middle + r).ceil() as i32;
    for y in from(cy)..to(cy) {
        for x in from(cx)..to(cx) {
            let mut covered = 0;
            for sy in 0..FINE {
                for sx in 0..FINE {
                    let part = |at: i32, sub: i32, middle: f32| {
                        (at as f32 + (sub as f32 + 0.5) / FINE as f32 - middle) / r
                    };
                    covered += i32::from(cup_covers(part(x, sx, cx), part(y, sy, cy)));
                }
            }
            if covered == 0 {
                continue;
            }
            let (across, down) = ((x as f32 + 0.5 - cx) / r, (y as f32 + 0.5 - cy) / r);
            let t = ((across + 0.6) / 1.2).clamp(0.0, 1.0);
            let mut rgb: [u8; 3] = std::array::from_fn(|i| lerp_u8(light[i], dark[i], t));
            // A stripe of light down the bowl.
            if (-0.72..-0.10).contains(&down) {
                let near = 1.0 - ((across + 0.27).abs() / 0.10).min(1.0);
                rgb = std::array::from_fn(|i| lerp_u8(rgb[i], gleam[i], 0.8 * near));
            }
            c.blend_cov(
                x,
                y,
                [rgb[0], rgb[1], rgb[2], 255],
                covered as f32 / (FINE * FINE) as f32,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trophy(about: &str) -> Trophy {
        Trophy {
            heading: "Trophy unlocked".into(),
            name: "Hooked".into(),
            about: about.into(),
            metal: Metal::Bronze,
        }
    }

    const LONG: &str = "Rob 3 stores in a row with your partner without losing your wanted level, and then some more \
                        until no two lines are enough for all that is said here.";

    #[test]
    fn the_card_is_opaque_and_small_at_every_size() {
        for (w, h) in [
            (1280, 720),
            (1920, 1080),
            (2560, 1440),
            (3440, 1440),
            (3840, 2160),
        ] {
            for size in [Size::Small, Size::Normal, Size::Large] {
                for about in ["", "Beat Cal in the fishing contest.", LONG] {
                    let pic = raster(&trophy(about), size, w, h);
                    assert_eq!(pic.pixels.len(), (pic.width * pic.height) as usize);
                    assert!(
                        !pic.alpha_blend && pic.pixels.iter().all(|p| p[3] == 255),
                        "copied, not blended"
                    );
                    assert!(
                        pic.width <= w * 6 / 10 + 2 && pic.height <= h / 6,
                        "{w}x{h} {size:?}: {}x{}",
                        pic.width,
                        pic.height
                    );
                }
            }
        }
        let [small, normal, large] = [Size::Small, Size::Normal, Size::Large]
            .map(|size| raster(&trophy("x"), size, 1920, 1080).height);
        assert!(small < normal && normal < large);
    }

    #[test]
    fn a_long_text_takes_a_second_line_and_no_third() {
        let height = |about: &str| raster(&trophy(about), Size::Normal, 1920, 1080).height;
        assert!(height("") < height("Short.") && height("Short.") < height(LONG));
        assert_eq!(height(LONG), height(&LONG.repeat(3)));
    }

    #[test]
    fn the_cup_is_whole_and_shows_its_metal() {
        assert!(
            cup_covers(0.0, -0.5) && cup_covers(0.0, 0.35) && cup_covers(0.45, 0.8),
            "bowl, stem and foot"
        );
        assert!(
            cup_covers(0.83, -0.38) && !cup_covers(0.62, -0.38),
            "a handle, and through it"
        );
        assert!(!cup_covers(0.4, 0.4) && !cup_covers(0.0, 1.0) && !cup_covers(0.95, -0.95));
        // The same on both sides.
        for i in 0..100 {
            let (x, y) = (i as f32 / 100.0, (i * 37 % 200) as f32 / 100.0 - 1.0);
            assert_eq!(cup_covers(x, y), cup_covers(-x, y));
        }
        let middle = |metal| {
            let pic = raster(
                &Trophy {
                    metal,
                    ..trophy("")
                },
                Size::Normal,
                1920,
                1080,
            );
            let across = (CUP_MIDDLE * menu_scale(1920, 1080)) as usize;
            pic.pixels[(pic.height / 2 * pic.width) as usize + across]
        };
        let [bronze, silver, gold] = [Metal::Bronze, Metal::Silver, Metal::Gold].map(middle);
        assert!(bronze != silver && silver != gold && bronze != gold);
    }

    #[test]
    fn it_lies_beside_the_readings_and_never_over_the_subtitles() {
        let whole = (0, 0, 1920, 1080);
        let card = (400, 80);
        for (spot, x, y) in [
            (Spot::Top, 760, 18),
            (Spot::TopLeft, 18, 18),
            (Spot::TopRight, 1502, 18),
            (Spot::Left, 18, 392),
            (Spot::Right, 1502, 392),
        ] {
            assert_eq!(at(spot, whole, card, 18, &[]), (x, y), "{spot:?}");
        }
        // Below the fps line in its corner, and below a notice that lies below another panel.
        assert_eq!(
            at(Spot::TopLeft, whole, card, 18, &[(12, 12, 200, 30)]),
            (18, 60)
        );
        assert_eq!(
            at(Spot::Top, whole, card, 18, &[(12, 12, 200, 30)]),
            (760, 18),
            "not in its way"
        );
        assert_eq!(
            at(
                Spot::Top,
                whole,
                card,
                18,
                &[(700, 90, 500, 40), (800, 16, 300, 60)]
            ),
            (760, 148)
        );
        // The whole panel of readings leaves no room under it.
        assert_eq!(
            at(Spot::TopLeft, whole, card, 18, &[(16, 16, 420, 760)]),
            (18, 18)
        );
        // Inside the picture where black bars are around it, and a card larger than the picture is no trouble.
        assert_eq!(
            at(Spot::TopLeft, (240, 135, 1440, 810), card, 18, &[]),
            (258, 153)
        );
        assert_eq!(at(Spot::TopRight, (0, 0, 300, 200), card, 18, &[]), (0, 18));
        for spot in [
            Spot::Top,
            Spot::TopLeft,
            Spot::TopRight,
            Spot::Left,
            Spot::Right,
        ] {
            keep_spot(spot);
            assert_eq!(super::spot(), spot);
        }
        keep_spot(Spot::default());
    }

    /// `XIAOHU_TROPHY_PICTURES=<folder>` writes the card as it is drawn, to
    /// look at it: rows of RGBA, its size in the name.
    #[test]
    fn pictures_to_look_at() {
        let Some(folder) = std::env::var_os("XIAOHU_TROPHY_PICTURES") else {
            return;
        };
        for (name, metal, about) in [
            ("bronze", Metal::Bronze, "Beat Cal in the fishing contest."),
            ("silver", Metal::Silver, LONG),
            ("gold", Metal::Gold, "Finish the last story mission."),
        ] {
            let pic = raster(
                &Trophy {
                    metal,
                    ..trophy(about)
                },
                Size::Normal,
                2560,
                1440,
            );
            let file = format!("{name}-{}x{}.rgba", pic.width, pic.height);
            std::fs::write(
                std::path::Path::new(&folder).join(file),
                pic.pixels.as_flattened(),
            )
            .unwrap();
        }
    }
}
