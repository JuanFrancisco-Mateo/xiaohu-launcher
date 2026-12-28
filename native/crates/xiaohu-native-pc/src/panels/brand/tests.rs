use super::grid::{Band, Panel, Row, Span, Tone};
use super::*;
use crate::panels::trophy::{Card, Metal, Spot};

/// The pictures everything is laid out for.
const PICTURES: [[u32; 2]; 4] = [[1280, 720], [1920, 1080], [3440, 1440], [3840, 2160]];

fn pill() -> Panel {
    let span = |column, text: &str, tone| Span { column, text: text.into(), tone };
    let spans = vec![span(0, "FPS:", Tone::Dim), span(5, "54.3", Tone::Heading), span(12, "FG:", Tone::Rgb(ink::FG)), span(16, "108.7", Tone::Rgb(ink::FG_VALUE))];
    Panel { columns: 21, rows: vec![Row { band: Band::Pill, spans }] }
}

/// Whether a box so large lies in the picture with its whole distance from the edges.
fn inside([w, h]: [u32; 2], at: [u32; 2], size: [u32; 2], inset: u32) -> bool {
    at[0] >= inset && at[1] >= inset && at[0] + size[0] + inset <= w && at[1] + size[1] + inset <= h
}

#[test]
fn the_fps_line_is_as_large_as_classics_and_lies_in_every_picture() {
    for picture in PICTURES {
        let mut panel = pill();
        let (scale, inset) = grid::fit(&mut panel, corner_scale(picture[1], None), picture).unwrap();
        let drawn = grid::raster(&panel, scale, 1.0);
        // (Classic's: 280 x 30 before scaling, three quarters of that on a screen at 100 %.)
        assert_eq!((scale, drawn.size(), inset), (0.75, [210, 23], 9), "{picture:?}");
        for corner in [[false, false], [true, false], [false, true], [true, true]] {
            assert!(inside(picture, in_corner([0, 0, picture[0], picture[1]], drawn.size(), inset, corner), drawn.size(), inset));
        }
        assert!(drawn.pixels.iter().all(|t| t[3] == 255));
        let [r, g, b, _] = drawn.pixels[(drawn.height / 2 * drawn.width) as usize];
        assert!(r > 230 && g > 140 && b < 80, "the orange line: {r} {g} {b}");
    }
    assert_eq!([corner_scale(1440, Some((144, 1440))), corner_scale(2160, Some((96, 1080))), corner_scale(720, Some((96, 0)))], [1.125, 1.5, 0.75]);
}

/// Which rows of the texels some words have ink in: from the first to the last.
fn ink_rows(text: &str, scale: f32, tone: Tone) -> (u32, u32) {
    let row = |text: &str| Row { band: Band::Plain, spans: vec![Span { column: 0, text: text.into(), tone }] };
    let of = |text| grid::raster(&Panel { columns: 12, rows: vec![row(""), row(text), row("")] }, scale, 1.0);
    let (with, without) = (of(text), of(""));
    let differ = |y: &u32| (0..with.width).any(|x| with.pixels[(y * with.width + x) as usize] != without.pixels[(y * with.width + x) as usize]);
    let rows: Vec<u32> = (0..with.height).filter(differ).collect();
    (rows[0], rows[rows.len() - 1])
}

#[test]
fn what_hangs_below_the_line_is_not_cut_off() {
    // (The scales of 1080, 1440 and 2160 lines on screens at 100 to 200 %, and the smallest.)
    for scale in [0.5, 0.75, 1.0, 1.125, 1.5, 2.0, 3.0] {
        for tone in [Tone::Dim, Tone::Value] {
            let (_, line) = ink_rows("o", scale, tone);
            let (top, _) = ink_rows("l", scale, tone);
            for letter in ["p", "g", "y", "q"] {
                let (_, end) = ink_rows(letter, scale, tone);
                // An "x" is about 0.55 of the letters' height, and a tail 0.2 of it or more.
                let least = (18.0 * scale * 0.92 * 0.15).round().max(1.0) as u32;
                assert!(end >= line + least, "{letter} at {scale}: ends at {end}, the line is at {line}");
                // It stays in its row, and so do the highest letters.
                let [from, to] = [14.0 + 22.0, 14.0 + 44.0].map(|n| (n * scale).round() as u32);
                assert!(top >= from && end <= to, "{letter} at {scale}: {top} to {end} in a row from {from} to {to}");
            }
        }
    }
}

#[test]
fn a_panel_too_high_for_the_picture_is_made_smaller_and_then_cut_off_below() {
    let row = Row { band: Band::Plain, spans: vec![Span { column: 0, text: "a row".into(), tone: Tone::Text }] };
    let mut panel = Panel { columns: 30, rows: vec![row.clone(); 30] };
    assert_eq!(grid::fit(&mut panel, 1.0, [1920, 1080]).unwrap().0, 1.0);
    assert_eq!(grid::fit(&mut panel, 1.5, [1920, 720]).unwrap().0, 1.0);
    assert_eq!(panel.rows.len(), 30);
    let (scale, inset) = grid::fit(&mut panel, 1.0, [1920, 200]).unwrap();
    let drawn = grid::raster(&panel, scale, 1.0);
    assert!(scale == 0.5 && panel.rows.len() < 20 && drawn.height + 2 * inset <= 200);
    assert!(grid::fit(&mut panel, 1.0, [100, 100]).is_none());
}

#[test]
fn a_notice_lies_at_the_top_of_every_picture_below_what_is_there() {
    for picture @ [w, h] in PICTURES {
        let whole = [0, 0, w, h];
        let inset = cards::notice_inset(w, h);
        for text in ["Screenshot: Xiaohu_2026-12-28_16-30-29.png".to_owned(), "First person".into(), format!("Saves: {}", "They are not here yet. ".repeat(30))] {
            let drawn = cards::raster_notice(&text, false, w, h);
            assert!(drawn.pixels.iter().all(|t| t[3] == 255));
            let at = at_top(whole, drawn.size(), inset, &[]);
            assert!(inside(picture, at, drawn.size(), inset), "{picture:?} {at:?} {:?}", drawn.size());
            let below = at_top(whole, drawn.size(), inset, &[[at[0] + 4, 10, 200, 60]]);
            assert_eq!(below[1], 70 + inset.max(8));
            assert_eq!(at_top(whole, drawn.size(), inset, &[[0, 10, 20, 60], [at[0], h - 80, 200, 60]]), at, "neither is in its way");
        }
    }
}

#[test]
fn a_trophy_has_classics_size() {
    let card = |about: &str| Card { heading: "Trophy unlocked".into(), name: "Hooked".into(), about: about.into(), metal: Metal::Bronze, size: 1.0, spot: Spot::Top };
    for [w, h] in PICTURES {
        let drawn = cards::raster_trophy(&card(&"Beat them all. ".repeat(40)), w, h);
        assert!(drawn.width <= w * 6 / 10 + 2 && drawn.height <= h / 6, "{w}x{h}: {:?}", drawn.size());
        assert!(cards::raster_trophy(&card("Once."), w, h).height < drawn.height);
    }
}

#[test]
fn what_lies_beside_the_games_picture_stays_black() {
    let of = |at: [u32; 2], size: [u32; 2]| [at[0], at[1], size[0], size[1]].into_iter().fold(0, |all, n| all << 16 | u64::from(n));
    assert_eq!(lies_in(0, [1920, 1080]), [0, 0, 1920, 1080]);
    let wide = lies_in(of([440, 0], [2560, 1440]), [3440, 1440]);
    assert_eq!(wide, [440, 0, 2560, 1440]);
    assert_eq!(in_corner(wide, [210, 23], 9, [false, false]), [449, 9]);
    assert_eq!(in_corner(wide, [210, 23], 9, [true, true]), [440 + 2560 - 219, 1440 - 32]);
    // (That of another size of the window counts no more.)
    assert_eq!(lies_in(of([440, 0], [2560, 1440]), [1920, 1080]), [0, 0, 1920, 1080]);
}

#[test]
fn the_name_is_ours() {
    assert!(title().starts_with("Xiaohu v") && version().len() > 4 && !version().contains(char::is_whitespace));
}
