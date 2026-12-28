//! The boxes that come by themselves: a notice, and a trophy won. From Classic's `overlay/menu_ui.rs` (`raster_notice`) and `overlay/trophy.rs`.
use super::canvas::{Canvas, MenuIcon, Picture, draw_icon, draw_info_icon, draw_text_centered_y, lerp_u8, wrap_proportional};
use super::font::{self, Weight};
use super::{ink, menu_scale};
use crate::panels::trophy::{Card, Metal};

/// How far a notice lies from the picture's edge, and a trophy.
pub(in crate::panels) fn notice_inset(back_w: u32, back_h: u32) -> u32 {
    (14.0 * menu_scale(back_w, back_h)).round().max(8.0) as u32
}

pub(in crate::panels) fn trophy_inset(back_w: u32, back_h: u32) -> u32 {
    (18.0 * menu_scale(back_w, back_h)).round().max(8.0) as u32
}

/// Rasterises a short non-interactive on-screen notice banner in Xiaohu's
/// obsidian + warm-amber pill style (same backdrop as the corner FPS pill,
/// rendered via zero-cost `CopyTextureRegion`).
pub(in crate::panels) fn raster_notice(text: &str, again: bool, back_w: u32, back_h: u32) -> Picture {
    let s = menu_scale(back_w, back_h);
    let traditional_cjk = xiaohu_native_core::i18n::language() == "zh-TW";
    let font_px = (14.5 * s).round().max(10.0) as u32;
    let bar_w = (4.0 * s).round().max(2.0);
    let pad_left = bar_w + 12.0 * s;
    let icon_r = 6.2 * s;
    let icon_gap = 9.0 * s;
    let pad_right = 16.0 * s;
    let text_x0 = pad_left + icon_r * 2.0 + icon_gap;
    let max_panel_w = ((back_w as f32) * 0.78).max(240.0).min(1100.0 * s);
    let max_text_w = (max_panel_w - text_x0 - pad_right).max(80.0).floor() as u32;

    let lines = wrap_proportional(text, max_text_w, font_px, Weight::Bold, traditional_cjk, 2);
    fn split_colon(line: &str) -> Option<(&str, &str)> {
        let (idx, sep_len) = line
            .find(':')
            .map(|i| (i, 1))
            .or_else(|| line.find('：').map(|i| (i, '：'.len_utf8())))?;
        Some((&line[..idx + sep_len], &line[idx + sep_len..]))
    }
    let widest_line = if lines.len() == 1 {
        if let Some((prefix, rest)) = split_colon(&lines[0]) {
            let (pw, _) = font::measure_proportional(prefix, font_px, Weight::Bold, 0, traditional_cjk);
            let (rw, _) = font::measure_proportional(rest, font_px, Weight::SemiBold, 0, traditional_cjk);
            pw + rw
        } else {
            font::measure_proportional(&lines[0], font_px, Weight::SemiBold, 0, traditional_cjk).0
        }
    } else {
        lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let w = if i == 0 { Weight::Bold } else { Weight::SemiBold };
                font::measure_proportional(l, font_px, w, 0, traditional_cjk).0
            })
            .max()
            .unwrap_or(0)
    };
    let width = ((text_x0 + widest_line as f32 + pad_right + 2.0).ceil() as u32)
        .clamp(120, back_w.max(120));
    let line_h = (font_px as f32 * 1.38).ceil();
    let pad_y = (10.0 * s).round().max(6.0);
    let height = ((pad_y * 2.0 + line_h * lines.len().max(1) as f32).ceil() as u32)
        .clamp(28, back_h.max(28));

    let mut pixels = vec![ink::GROUND; (width * height) as usize];
    let mut c = Canvas {
        pixels: &mut pixels,
        width: width as i32,
        height: height as i32,
    };
    c.draw_pill_backdrop(s);

    let mid_y = height as f32 * 0.5;
    // (The arrow in a circle is for what waits for a new start.)
    if again {
        draw_icon(&mut c, MenuIcon::Restart, pad_left + icon_r, mid_y, icon_r, s, ink::AMBER_ICON);
    } else {
        draw_info_icon(&mut c, pad_left + icon_r, mid_y, icon_r, s, ink::AMBER_ICON);
    }

    let tx0 = text_x0.round() as i32;
    let clip_x = (width as f32 - pad_right + 2.0).round() as i32;
    if lines.len() == 1 {
        let line = &lines[0];
        if let Some((prefix, rest)) = split_colon(line) {
            let adv = draw_text_centered_y(
                &mut c,
                tx0,
                mid_y,
                prefix,
                font_px,
                Weight::Bold,
                0,
                traditional_cjk,
                ink::HEADING,
                Some(clip_x),
            );
            draw_text_centered_y(
                &mut c,
                tx0 + adv,
                mid_y,
                rest,
                font_px,
                Weight::SemiBold,
                0,
                traditional_cjk,
                ink::NOTICE,
                Some(clip_x),
            );
        } else {
            draw_text_centered_y(
                &mut c,
                tx0,
                mid_y,
                line,
                font_px,
                Weight::SemiBold,
                0,
                traditional_cjk,
                ink::NOTICE_ALONE,
                Some(clip_x),
            );
        }
    } else if lines.len() >= 2 {
        let y0 = mid_y - line_h * 0.5;
        let y1 = mid_y + line_h * 0.5;
        draw_text_centered_y(
            &mut c,
            tx0,
            y0,
            &lines[0],
            font_px,
            Weight::Bold,
            0,
            traditional_cjk,
            ink::HEADING,
            Some(clip_x),
        );
        draw_text_centered_y(
            &mut c,
            tx0,
            y1,
            &lines[1],
            font_px,
            Weight::SemiBold,
            0,
            traditional_cjk,
            ink::NOTICE,
            Some(clip_x),
        );
    }

    Picture {
        width,
        height,
        pixels,
    }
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
pub(in crate::panels) fn raster_trophy(trophy: &Card, back_w: u32, back_h: u32) -> Picture {
    let s = menu_scale(back_w, back_h) * trophy.size;
    let traditional_cjk = xiaohu_native_core::i18n::language() == "zh-TW";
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

    let mut pixels = vec![ink::GROUND; (width * height) as usize];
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
        ink::HEADING,
    );
    line(
        EDGE + TO_NAME,
        &trophy.name,
        name_px,
        Weight::Bold,
        ink::TROPHY_NAME,
    );
    for (i, text) in about.iter().enumerate() {
        let middle = EDGE + TO_NAME + TO_ABOUT + TO_SECOND * i as f32;
        line(middle, text, about_px, Weight::Regular, ink::TROPHY_ABOUT);
    }

    Picture {
        width,
        height,
        pixels,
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
        Metal::Bronze => [ink::BRONZE_LIGHT, ink::BRONZE_DARK, ink::BRONZE_GLEAM],
        Metal::Silver => [ink::SILVER_LIGHT, ink::SILVER_DARK, ink::SILVER_GLEAM],
        Metal::Gold => [ink::GOLD_LIGHT, ink::GOLD_DARK, ink::GOLD_GLEAM],
    }
}

/// The cup around `(cx, cy)`, `r` pixels from its middle to its edge.
fn draw_cup(c: &mut Canvas<'_>, cx: f32, cy: f32, r: f32, metal: Metal) {
    /// Points looked at in a pixel, each way.
    const FINE: i32 = 4;
    let [light, dark, gleam] = colours(metal);
    if metal == Metal::Gold {
        c.glow_dot(cx, cy - 0.2 * r, 0.3 * r, 0.9 * r, ink::GOLD_GLOW);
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
