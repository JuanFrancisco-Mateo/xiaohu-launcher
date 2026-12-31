use super::super::brand::grid::{Band, Tone};
use super::*;
use crate::render::rr::State;

/// Figures as a game has them.
fn facts() -> Facts {
    let mut numbers = Figures::of_frames(&(0..3000).map(|i| if i % 97 == 0 { 31.0 } else { 16.4 + (i % 7) as f32 * 0.1 }).collect::<Vec<_>>());
    (numbers.card, numbers.processor, numbers.waiting) = (Some(97.0), Some([41.0, 55.0]), 12);
    let mut held = [0.0; KINDS];
    for (on, us) in [(On::Card, 5200.0), (On::Screen, 900.0), (On::Lists, 700.0), (On::Buffers, 610.0), (On::Pages, 90.0), (On::Heaps, 20.0)] {
        held[on as usize] = us;
    }
    let gb = |n: f64| (n * f64::from(1 << 30)) as u64;
    Facts {
        numbers,
        size: [2560, 1440],
        model: "Xbox Series X",
        build: "v2026.12.23.01",
        made: Made { output: [2560, 1440], upscaler: Some(("DLSS", [1704, 960])), hdr: true, reflex: 1, rays: true, reconstruction: State::Off, fsr_version: None, fg_version: None, antilag2: None },
        each: Some(Each { draws: 5312.0, late: 0.0, held }),
        reflex: Some(37.4),
        pipelines: 8421,
        card: Some([[gb(8.6), gb(11.0)], [gb(0.7), gb(15.6)]]),
        kept: Kept { files: gb(4.1), later: 0, free: gb(0.3), drawn: gb(1.7), buffers: gb(1.9), rays: gb(0.3), upscaler: gb(0.2), screen_views: gb(0.08) },
        memory: Some(Memory { committed: gb(14.2), all: gb(31.2), left: gb(30.1) }),
        warm: Some(("64 °C".into(), temps::Heat::Normal)),
        lanes: None,
        specs: ["CPU RYZEN 7 7800X3D 8-CORE", "GPU GEFORCE RTX 5070  12 GB"].map(str::to_owned).to_vec(),
        cost: 12.0,
    }
}

/// Everything there is.
fn whole() -> Look {
    let mut look = Look::default();
    for key in ["stats_game", "stats_picture", "stats_specs", "stats_cost", "stats_gpu_temp"] {
        look.set(key, "1");
    }
    look
}

/// The rows of a name and a value.
fn values(panel: &Panel) -> Vec<(&str, &str, Tone)> {
    panel.rows.iter().filter(|r| r.band == Band::Plain && r.spans.len() == 2).map(|r| (r.spans[0].text.as_str(), r.spans[1].text.as_str(), r.spans[1].tone)).collect()
}

fn value(panel: &Panel, of: &str) -> Option<(String, Tone)> {
    values(panel).iter().find(|v| v.0 == of).map(|v| (v.1.to_owned(), v.2))
}

#[test]
fn f3_shows_all_or_nothing() {
    assert_eq!([0, 1, 2].map(shown_or_not), [2, 0, 0]);
}

#[test]
fn the_fps_line_says_classics_words() {
    let _words = crate::panels::WORDS.read().unwrap_or_else(|e| e.into_inner());
    let short = rows::Short::default();
    let words = |numbers: &Figures, detail, slow| rows::pill(numbers, detail, slow, &short).rows[0].spans.iter().map(|s| (s.column, s.text.clone())).collect::<Vec<_>>();
    let mut numbers = Figures { frame: Some(1000.0 / 54.3), ..Figures::default() };
    let of = |list: &[(u16, &str)]| list.iter().map(|&(at, text)| (at, text.to_owned())).collect::<Vec<_>>();
    assert_eq!(words(&numbers, false, None), of(&[(0, "FPS:"), (5, "54.3")]));
    numbers.shown = Some(108.7);
    let both = [(0, "FPS:"), (5, "54.3"), (12, "FG:"), (16, "108.7")];
    assert_eq!(words(&numbers, false, Some(20.0)), of(&both));
    assert_eq!(rows::pill(&numbers, false, None, &short).columns, 21);
    // More of it, if the player wants that.
    assert_eq!(words(&numbers, true, Some(20.0))[4..], of(&[(24, "MS:"), (28, "18.4"), (35, "1%:"), (39, "50.0")]));
    // Hardly any memory left is said below it.
    let low = rows::Short { left: Some(1 << 30), shared: Some([15 << 30, 16 << 30]) };
    let panel = rows::pill(&numbers, false, None, &low);
    assert_eq!((panel.rows.len(), panel.rows[1].spans[0].text.as_str(), panel.rows[2].spans[0].text.as_str()), (5, "! LOW COMMIT: 1.0 GB LEFT", "! SHARED GPU 93% 15.0/16.0G"));
    assert!(panel.rows.iter().flat_map(|r| &r.spans).all(|s| usize::from(s.column) + s.text.chars().count() <= usize::from(panel.columns)));
}

#[test]
fn the_panel_has_classics_rows_by_itself_and_the_others_if_they_are_wanted() {
    let _words = crate::panels::WORDS.read().unwrap_or_else(|e| e.into_inner());
    let mut facts = facts();
    facts.numbers.shown = Some(118.4);
    let panel = facts.panel(&Look::default());
    let head: Vec<_> = panel.rows[1].spans.iter().map(|s| s.text.as_str()).collect();
    assert_eq!((panel.rows[0].spans[0].text.as_str(), &head[1..3]), ("XIAOHU // PERF", &["(118)", "fps"][..]));
    assert!(matches!(&panel.rows[2].band, Band::Bars(bars) if bars.len() == rows::GRAPH));
    let names: Vec<_> = values(&panel).iter().map(|v| v.0.to_owned()).collect();
    assert_eq!(names[..8], ["1% low", "0.1% low", "longest", "GPU", "CPU", "Commit", "VRAM", "Budget left"]);
    assert_eq!(value(&panel, "VRAM").unwrap(), ("8.6 / 11.0 GB".into(), Tone::Value));
    assert_eq!(value(&panel, "compiling").unwrap(), ("12".into(), Tone::Warn));
    assert!(value(&panel, "Scene").is_none() && value(&panel, "Console").is_none());
    let all = facts.panel(&whole());
    for (name, said) in [("Scene", "1704 x 960"), ("Output", "2560 x 1440 HDR"), ("Upscaler", "DLSS"), ("Console", "Series X"), ("Draws", "5312"), ("waits for the card", "5.2 ms"), ("held up, all threads", "7.5 ms"), ("ray structures", "307 MB"), ("upscaler & FG", "204 MB"), ("screen & views", "81 MB")] {
        assert_eq!(value(&all, name).map(|v| v.0).as_deref(), Some(said), "{name}");
    }
    assert_eq!(facts.held_by(On::Card), 5200.0);
    // Before there is a frame or a card there is little to say, and nothing is divided by nought.
    let none = Facts::default().panel(&whole());
    assert_eq!(value(&none, "1% low").map(|v| v.0).as_deref(), Some("-"));
    assert!(value(&none, "VRAM").is_none() && value(&none, "Draws").is_none());
}

#[test]
fn the_upscaler_s_line_says_what_ray_reconstruction_does() {
    let _words = crate::panels::WORDS.read().unwrap_or_else(|e| e.into_inner());
    let mut facts = facts();
    for (state, want, tone) in [
        (State::Off, "DLSS", Tone::Value),
        (State::Waits, "DLSS + RR waits", Tone::Value),
        (State::Makes, "DLSS + RR", Tone::Value),
        (State::Filtered { next: true }, "DLSS + RR (restart)", Tone::Warn),
        (State::Filtered { next: false }, "DLSS + RR (filtered)", Tone::Warn),
        (State::Not("ray tracing is off".into()), "DLSS, no RR", Tone::Warn),
    ] {
        facts.made.reconstruction = state;
        assert_eq!(value(&facts.panel(&whole()), "Upscaler"), Some((want.into(), tone)));
    }
}

#[test]
fn what_is_not_as_it_should_be_has_a_line() {
    let _words = crate::panels::WORDS.read().unwrap_or_else(|e| e.into_inner());
    let mut facts = facts();
    assert!(["frame gen", "Frame gen", "PCIe lanes", "Window"].iter().all(|name| value(&facts.panel(&whole()), name).is_none()));
    (facts.numbers.less, facts.lanes, facts.size) = (Some([3, 2]), Some(2), [1920, 1080]);
    facts.made.reflex = render::reflex::RESTING;
    let panel = facts.panel(&whole());
    for (name, said) in [("Frame gen", "2x of 3x"), ("PCIe lanes", "only 2"), ("Window", "1920 x 1080"), ("Reflex", "rests (XeSS)")] {
        assert_eq!(value(&panel, name).map(|v| v.0).as_deref(), Some(said));
    }
}

/// Textures that only stay while there is room fill a large card. That is no lack of memory, and the panel says what it is.
#[test]
fn a_card_filled_with_what_stays_for_later_is_not_called_full() {
    let _words = crate::panels::WORDS.read().unwrap_or_else(|e| e.into_inner());
    let gb = |n: f64| (n * f64::from(1 << 30)) as u64;
    let row = |later: f64| {
        let mut f = facts();
        f.card = Some([[gb(11.4), gb(11.0)], [0, gb(8.0)]]);
        f.kept.later = gb(later);
        let panel = f.panel(&Look::default());
        (value(&panel, "VRAM").unwrap().1, value(&panel, "kept for later").map(|v| v.0))
    };
    assert_eq!(row(2.0), (Tone::Value, Some("2.0 GB".into())));
    assert_eq!(row(0.0), (Tone::Warn, None));
}

#[test]
fn what_is_counted_is_said_for_each_frame() {
    let _words = crate::panels::WORDS.read().unwrap_or_else(|e| e.into_inner());
    let before = Counted { frames: 100, draws: 1000, ..Default::default() };
    let mut now = Counted { frames: 110, draws: 51_000, late: 20, ..Default::default() };
    now.held[On::Mapping as usize] = 30_000_000;
    now.held[On::Heaps as usize] = 10_000_000;
    let each = Each::between(&before, &now).unwrap();
    assert_eq!((each.draws, each.late), (5000.0, 2.0));
    assert_eq!((each.held[On::Mapping as usize], each.held[On::Heaps as usize]), (2000.0, 1000.0), "microseconds, and none of them twice");
    assert_eq!(Each::between(&now, &now), None);
}

#[test]
fn what_says_the_same_is_not_painted_again() {
    let _words = crate::panels::WORDS.read().unwrap_or_else(|e| e.into_inner());
    let mut laid = Laid::default();
    let panel = facts().panel(&whole());
    let mut lay = |picture, scale, right| laid.lay(panel.clone(), &Look::default(), picture, scale, right, 1.0).unwrap();
    let first = lay([2560, 1440], 1.0, false);
    assert!(Arc::ptr_eq(&first, &lay([2560, 1440], 1.0, false)));
    assert_eq!(first.at, [12, 12]);
    let right = lay([2560, 1440], 1.0, true);
    assert_eq!(right.at, [2560 - 12 - right.size[0], 12]);
    // However small the picture and however large the player wants it, it lies in it.
    for picture in [[1280, 720], [3840, 2160], [640, 360]] {
        let pane = lay(picture, 2.5, true);
        assert!((0..2).all(|i| pane.at[i] + pane.size[i] <= picture[i]), "{picture:?}: {:?} at {:?}", pane.size, pane.at);
        assert_eq!(pane.texels.len() as u32, pane.size[0] * pane.size[1]);
    }
}

/// This PC and nothing drawn: every question has an answer or none, and the panel is there.
#[test]
fn it_is_there_before_the_first_frame() {
    let _words = crate::panels::WORDS.read().unwrap_or_else(|e| e.into_inner());
    let (mut overlay, now) = (Overlay::default(), Instant::now());
    let numbers = Figures::of_frames(&[]);
    for (i, all) in [true, true, false].into_iter().enumerate() {
        assert!(overlay.pane(&numbers, all, [1920, 1080], now + EVERY * i as u32).is_some());
    }
}

/// Both sizes over a picture, as files to look at: in the folder `pictures` of the folder that was built in.
#[test]
fn pictures_of_both_sizes() {
    let _words = crate::panels::WORDS.read().unwrap_or_else(|e| e.into_inner());
    let folder = std::env::current_exe().unwrap().ancestors().nth(3).unwrap().join("pictures");
    std::fs::create_dir_all(&folder).unwrap();
    let mut facts = facts();
    facts.numbers.shown = Some(118.4);
    let pill = rows::pill(&facts.numbers, false, None, &rows::Short::default());
    for (name, panel) in [("line", pill), ("panel", facts.panel(&Look::default())), ("panel-all", facts.panel(&whole()))] {
        for picture in [[1280, 720], [1920, 1080], [3440, 1440], [3840, 2160]] {
            let pane = Laid::default().lay(panel.clone(), &Look::default(), picture, 1.0, false, 1.0).unwrap();
            let rgb: Vec<u8> = pane.texels.iter().flat_map(|&t| [16, 8, 0].map(|by| (t >> by) as u8)).collect();
            std::fs::write(folder.join(format!("{name}-{}.png", picture[1])), render::pictures::png(pane.size, &rgb)).unwrap();
        }
    }
}
