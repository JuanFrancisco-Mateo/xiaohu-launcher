//! "60 fps" by the card and the picture (on by itself for every RTX; `XIAOHU_NATIVE_FPS60_CLEVER=0`: as before, one set for an RTX 40 or 50 alone, in
//! [`super::begin`]): one table of what it says on which card. It counts only where the player has turned "60 fps" on.
//!
//! Only one thing is measured: an RTX 4070 at 2560x1440 with Balanced drew 63 frames a second in the city by day (29 Dec 2026). The rest is reckoned from
//! that, from players' records and from what the cards do in other games, so an RTX 40 or 50 of more than 8 GB has at 2560x1440 what it had before this
//! table. A Radeon has rows here too, but gets them only with `=1`: none of them was ever run on one.
use std::path::Path;
use std::sync::OnceLock;

use super::begin::{MODEL, RECONSTRUCTION, SCALE, SIXTY_SET};
use super::rig::{self, Pace};
use xiaohu_native_core::i18n;

const SWITCH: &str = "XIAOHU_NATIVE_FPS60_CLEVER";
const RAYS: &str = "XIAOHU_NATIVE_RAY_TRACING";
const FAR: &str = "XIAOHU_NATIVE_OPTIMISED";
const LEAD: &str = "XIAOHU_NATIVE_REFLEX_OWN_LEAD";
/// All it may say. What a variable from outside says of one of them goes first.
const ALL: [&str; 6] = [MODEL, SCALE, FAR, LEAD, RAYS, RECONSTRUCTION];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Said {
    Off,
    /// Nothing is said: for an RTX.
    ByItself,
    /// `1`: for a Radeon RX 6000, 7000 or 9000 as well.
    On,
    /// `small`, for a test on a larger card: as if the card had 8 GB.
    Small,
}

fn meant(text: Option<&str>) -> Said {
    match text.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Said::On,
        "small" => Said::Small,
        "0" | "off" | "false" | "no" => Said::Off,
        _ => Said::ByItself,
    }
}

fn said() -> Said {
    static SAID: OnceLock<Said> = OnceLock::new();
    *SAID.get_or_init(|| match meant(std::env::var(SWITCH).ok().as_deref()) {
        // (`XIAOHU_NATIVE_FPS60_SHARP=1` is made for the one set, and goes on doing what it did.)
        Said::ByItself if xiaohu_native_core::switch::on("XIAOHU_NATIVE_FPS60_SHARP") => Said::Off,
        said => said,
    })
}

pub(crate) fn is_clever() -> bool {
    said() != Said::Off
}

/// Whether 60 frames a second are to be had in the city by day; the worse one comes later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Hope {
    Sixty,
    /// Just so, with nothing to spare.
    Near,
    Below,
}
use Hope::{Below, Near, Sixty};

/// What "60 fps" goes by on one kind of card.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    /// The DLSS model. None: a card without DLSS, and so without Reflex and our own lead.
    model: Option<&'static str>,
    /// So many pixels of the world it draws in time, with the rest of "60 fps".
    pixels: f64,
    /// The same where Ray Reconstruction makes the pictures, which takes 1.5 to 3 ms more than model K. 0: it always rests.
    beside: f64,
    /// Rays are turned off.
    no_rays: bool,
    /// Without rays, and with them.
    hope: [Hope; 2],
    /// An RTX 40 or 50 of more than 8 GB: at 2560x1440 it has Balanced, as without the switch.
    as_before: bool,
}

/// RTX 4080, 4090, 5080, 5090. From one player's RTX 5080: 24.3 ms at 3.69 million pixels, 5.2 of them for Ray Reconstruction, with generated pictures.
const LARGE: Row = Row { model: Some("k"), pixels: 2.8e6, beside: 2.1e6, no_rays: false, hope: [Sixty, Sixty], as_before: true };
/// RTX 4070 and 5070: 15.8 ms at 1.24 million, and 3 to 4 ms for each million more.
const MIDDLE: Row = Row { model: Some("k"), pixels: 1.4e6, beside: 0.95e6, no_rays: false, hope: [Sixty, Sixty], as_before: true };
/// The other RTX 40 and 50 of more than 8 GB, laptops' and those for work too. They keep rays, and stay below 60 with them.
const LESSER: Row = Row { model: Some("k"), pixels: 0.8e6, beside: 0.0, no_rays: false, hope: [Below, Below], as_before: true };
/// Those of 8 GB or less: an RTX 5060 Ti took 25.3 ms at 2560x1440 with rays and Ray Reconstruction, and its memory was full.
const SMALL: Row = Row { no_rays: true, as_before: false, ..LESSER };
/// RTX 3080 and 3090: about an RTX 4070, and a little less.
const OLD_LARGE: Row = Row { pixels: 1.35e6, beside: 0.0, hope: [Near, Near], as_before: false, ..MIDDLE };
/// The other RTX 30, and the RTX 20: near 60 at 1920x1080 at the most, and without rays (about 2.5 ms on an RTX 2080 Ti). K for an RTX 3070, E for the rest.
const OLD: Row = SMALL;
/// RX 7900 and 9070: 12.7 ms at 1120x624 without rays and 14.1 at 1477x831 with them.
const RADEON_LARGE: Row = Row { model: None, pixels: 1.7e6, beside: 0.0, no_rays: false, hope: [Sixty, Near], as_before: false };
/// RX 6800 XT, 6900, 6950, 7800: an RX 6950 XT took 17.4 ms at 1280x720 without rays and 19.2 with them.
const RADEON_MIDDLE: Row = Row { pixels: 1.1e6, no_rays: true, hope: [Near, Below], ..RADEON_LARGE };
/// The other RX 6000, 7000 and 9000. An RX 9060 XT took 19 to 20 ms at 1280x720 without rays.
const RADEON_SMALL: Row = Row { pixels: 0.8e6, no_rays: true, hope: [Below, Below], ..RADEON_LARGE };

/// The row for a card by its name and its bytes. None: "60 fps" is not for it.
fn row_of(card: &str, memory: u64) -> Option<Row> {
    let upper = card.to_ascii_uppercase();
    // (A laptop's card of the same number is slower.)
    let number = if upper.contains("LAPTOP") { 0 } else { rig::rtx_model(card).unwrap_or(0) };
    let ti = upper.contains(" TI");
    if crate::render::is_rtx_40_or_50(card) {
        // (Of those an RTX 5060 Ti alone comes to 60 at 1920x1080 without rays, and an RTX 4070 or 5070, were there one so small.)
        let hope = if matches!(number, 4070..=4099 | 5070..=5099) || (number == 5060 && ti) { [Near, Below] } else { [Below, Below] };
        return Some(match number {
            _ if crate::settings::is_small(memory) => Row { hope, ..SMALL },
            4080..=4099 | 5080..=5099 => LARGE,
            4070..=4079 | 5070..=5079 => MIDDLE,
            _ => Row { hope, ..LESSER },
        });
    }
    if let Some((fast, model)) = crate::render::older_rtx(card) {
        let hope = if number == 3070 || (number == 2080 && ti) { [Near, Below] } else { [Below, Below] };
        return Some(if fast { OLD_LARGE } else { Row { model: Some(model), hope, ..OLD } });
    }
    rig::radeon_pace(card).map(|pace| match pace {
        Pace::Fast => RADEON_LARGE,
        Pace::Middle => RADEON_MIDDLE,
        Pace::Slow => RADEON_SMALL,
    })
}

/// Whether "60 fps" can be chosen on the card of this name.
fn offers(card: &str, said: Said) -> bool {
    row_of(card, 0).is_some() && (rig::radeon_pace(card).is_none() || matches!(said, Said::On | Said::Small))
}

/// What is chosen, and where.
#[derive(Clone, Debug)]
struct Here<'a> {
    card: &'a str,
    memory: u64,
    /// The size of the finished picture.
    picture: (u32, u32),
    /// The part of the width that is drawn, and DLSS's model by its number; none: nobody chose.
    scale: Option<f64>,
    model: Option<f64>,
    rays: bool,
    reconstruction: bool,
    /// `XIAOHU_NATIVE_FPS60_RR_RESTS`: Ray Reconstruction is to rest whatever the card can do.
    rests: bool,
    /// Generated pictures come on top (2.5 to 3.9 ms a frame on an RTX 4070, and our own lead rests).
    generates: bool,
    /// What variables from outside say something of.
    fixed: Vec<&'static str>,
}

/// What stays whatever the table says, besides what is said outside. An RTX 40 or 50 had the button before there was a table, and its text said that ray tracing
/// stays as the player has it; Ray Reconstruction went on, too. (With 8 GB the launcher has no rays by itself: who has them there chose them.)
fn as_promised(card: &str, rays: bool, reconstruction: bool, rests: bool) -> Vec<&'static str> {
    let before = crate::render::is_rtx_40_or_50(card);
    [(RAYS, before && rays), (RECONSTRUCTION, before && reconstruction && !rests)].into_iter().filter(|&(_, stays)| stays).map(|(name, _)| name).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Plan {
    card: String,
    picture: (u32, u32),
    /// The variables and what they get. What costs no more already stays, and so does what is said outside.
    pub(super) rows: Vec<(&'static str, &'static str)>,
    hope: Hope,
    /// The most of the width that is drawn. What a player chose stays up to there.
    step: f64,
    /// Ray Reconstruction goes on and makes the pictures.
    beside: bool,
}

/// How much of the width it may have drawn, the finest first. Less is the player's own choice, and stays.
const STEPS: [(&str, f64); 3] = [("quality", 2.0 / 3.0), ("balanced", BALANCED), ("performance", PERFORMANCE)];
const BALANCED: f64 = 0.58;
const PERFORMANCE: f64 = 0.5;

/// All that "60 fps" says here. None: it is not for this card.
fn plan(here: &Here) -> Option<Plan> {
    /// A picture twice as wide as high or wider shows more of the world, so there is more to draw besides the pixels [reckoned].
    const WIDE: f64 = 1.2;
    /// More of the width than Balanced only where the card has some time left with it: the button aims at 60 and not at the finest picture.
    const TO_SPARE: f64 = 0.9;
    /// Model E: on older cards K takes much longer than that one, so it stays.
    const E: f64 = 5.0;
    let row = row_of(here.card, here.memory)?;
    let free = |variable: &str| !here.fixed.contains(&variable);
    let (w, h) = here.picture;
    let pixels = f64::from(w) * f64::from(h) * if w >= 2 * h { WIDE } else { 1.0 };

    // (There it has all that it had before this table, Ray Reconstruction with it.)
    let before = row.as_before && here.picture == (2560, 1440);
    let rays = here.rays && !(row.no_rays && free(RAYS));
    // (It goes on where the card has time for it at Performance. Where the player has no rays it makes no picture, and stays as it is.)
    let has_time = rays && pixels * PERFORMANCE * PERFORMANCE <= row.beside;
    let goes_on = here.reconstruction && (!free(RECONSTRUCTION) || (!here.rests && (before || has_time || !here.rays)));
    let beside = goes_on && rays;
    // (Where it stays without the time for it there is no telling what is left: the picture is as without it, and 60 are not promised.)
    let room = if beside && has_time { row.beside } else { row.pixels };

    let most = if here.generates || before { BALANCED } else { 1.0 };
    let fits = |part: f64| part <= most && (before || pixels * part * part <= if part > BALANCED { room * TO_SPARE } else { room });
    let (word, step) = STEPS.into_iter().find(|&(_, part)| fits(part)).unwrap_or(STEPS[STEPS.len() - 1]);
    let kept = here.scale.filter(|&part| !free(SCALE) || part <= step);

    let mut rows = Vec::new();
    let mut say = |variable: &'static str, value: &'static str| {
        if free(variable) {
            rows.push((variable, value));
        }
    };
    if let Some(model) = row.model.filter(|_| here.model != Some(E)) {
        say(MODEL, model);
    }
    if kept.is_none() {
        say(SCALE, word);
    }
    say(FAR, SIXTY_SET);
    if row.model.is_some() {
        say(LEAD, "1");
    }
    if here.rays && !rays {
        say(RAYS, "off");
    }
    if here.reconstruction && !goes_on {
        say(RECONSTRUCTION, "0");
    }

    // How full the frame is then. (An RTX 4070 at 3440x1440 with Performance is at 1.06 and reckoned at 58 to 61 frames a second.)
    let drawn = kept.unwrap_or(step);
    let full = pixels * drawn * drawn / room;
    let by_size = match full {
        _ if beside && !has_time => Below,
        _ if here.generates => if full <= 0.5 { Near } else { Below },
        _ if full <= 0.9 => Sixty,
        _ if full <= 1.1 => Near,
        _ => Below,
    };
    Some(Plan { card: here.card.to_owned(), picture: here.picture, rows, hope: row.hope[usize::from(rays)].max(by_size), step, beside })
}

static PLAN: OnceLock<Option<Plan>> = OnceLock::new();

/// Before the settings are read: what "60 fps" says on this PC, whether it is chosen or not. Changes nothing.
pub(super) fn find(settings: &Path) -> Option<&'static Plan> {
    let found = PLAN.get_or_init(|| {
        let word = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let console = |memory| word("XIAOHU_NATIVE_CONSOLE").or_else(|| super::super::console_of(super::super::menu_value(settings, "console"), memory));
        let chosen = crate::settings::before_load(settings, |memory| console(memory).is_some_and(|which| which.trim().eq_ignore_ascii_case("series-s")));
        let card = chosen.card.as_deref().filter(|card| offers(card, said()))?;
        let rests = xiaohu_native_core::switch::on("XIAOHU_NATIVE_FPS60_RR_RESTS");
        let outside = ALL.into_iter().filter(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()) && !super::super::by_menu(name));
        let here = Here {
            card,
            memory: if said() == Said::Small { 8 << 30 } else { chosen.memory },
            // (Neither a size nor a screen is known: as at the size that was measured.)
            picture: chosen.output.unwrap_or((2560, 1440)),
            scale: chosen.scale,
            model: chosen.model,
            rays: chosen.rays,
            reconstruction: chosen.reconstruction,
            rests,
            generates: chosen.generates,
            fixed: outside.chain(as_promised(card, chosen.rays, chosen.reconstruction, rests)).collect(),
        };
        let plan = plan(&here);
        tracing::info!("menu: \"60 fps\" by the card and the picture ({SWITCH}): {here:?}: {plan:?}");
        plan
    });
    found.as_ref()
}

/// Whether "60 fps" can be chosen on the card of this name.
pub(super) fn is_for(card: &str) -> bool {
    offers(card, said())
}

/// The most of the width it lets the render scale have, in percent. None: nothing was found for this PC.
pub(super) fn ends_at() -> Option<u32> {
    found().map(|plan| (plan.step * 100.0).round() as u32)
}

fn found() -> Option<&'static Plan> {
    PLAN.get().and_then(Option::as_ref)
}

/// Whether it says what this variable is.
pub(super) fn says(variable: &str) -> bool {
    found().is_some_and(|plan| plan.rows.iter().any(|(of, _)| *of == variable))
}

/// For the row in the menu: what it does on this PC, what one gives up for it, and whether 60 are to be had. None without the switch.
pub(in crate::panels::f1) fn note() -> Option<String> {
    let plan = found()?;
    let one = |&(variable, value): &(&str, &str)| match variable {
        MODEL => i18n::format("look.sixty.model", &[&value.to_ascii_uppercase()]),
        SCALE => {
            let part = STEPS.iter().find(|(word, _)| *word == value).map_or(1.0, |(_, part)| *part);
            i18n::format("look.sixty.size", &[&(part * 100.0).round()])
        }
        FAR => i18n::text("look.sixty.far").to_owned(),
        LEAD => i18n::text("look.sixty.lead").to_owned(),
        RAYS => i18n::text("look.sixty.rays").to_owned(),
        _ => i18n::text("look.sixty.reconstruction").to_owned(),
    };
    let does = plan.rows.iter().map(one).collect::<Vec<_>>().join("; ");
    let hope = i18n::text(match plan.hope {
        Sixty => "look.sixty.hope_yes",
        Near => "look.sixty.hope_near",
        Below => "look.sixty.hope_no",
    });
    let (w, h) = plan.picture;
    let note = i18n::format("look.sixty.note", &[&plan.card, &format!("{w}x{h}"), &does, &hope]);
    // (What the player can do about it: it was chosen, and goes on.)
    Some(if plan.beside && plan.hope != Sixty { format!("{note} {}", i18n::text("look.sixty.reconstruction_costs")) } else { note })
}

#[cfg(test)]
mod tests {
    use super::super::begin::{SIXTY, costs_less};
    use super::*;

    const GB: u64 = 1 << 30;

    /// With rays and nothing else chosen.
    fn here(card: &str, gb: u64, picture: (u32, u32)) -> Here<'_> {
        Here { card, memory: gb * GB, picture, scale: None, model: None, rays: true, reconstruction: false, rests: false, generates: false, fixed: Vec::new() }
    }

    fn value(plan: &Plan, variable: &str) -> Option<&'static str> {
        plan.rows.iter().find(|(of, _)| *of == variable).map(|(_, value)| *value)
    }

    #[test]
    fn sixty_by_the_card_and_the_picture() {
        const SIZES: [(u32, u32); 4] = [(1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160)];
        let (q, b, p) = ("quality", "balanced", "performance");
        // The card, its GB, the model, whether rays go, and for each size how it is drawn and what comes of it.
        type Line = (&'static str, u64, Option<&'static str>, bool, [(&'static str, Hope); 4]);
        let table: [Line; 14] = [
            ("NVIDIA GeForce RTX 4070", 12, Some("k"), false, [(q, Sixty), (b, Sixty), (p, Near), (p, Below)]),
            ("NVIDIA GeForce RTX 5070 Ti", 16, Some("k"), false, [(q, Sixty), (b, Sixty), (p, Near), (p, Below)]),
            ("NVIDIA GeForce RTX 5080", 16, Some("k"), false, [(q, Sixty), (b, Sixty), (b, Sixty), (b, Near)]),
            ("NVIDIA GeForce RTX 5060 Ti", 16, Some("k"), false, [(b, Below), (b, Below), (p, Below), (p, Below)]),
            ("NVIDIA GeForce RTX 4080 Laptop GPU", 12, Some("k"), false, [(b, Below), (b, Below), (p, Below), (p, Below)]),
            ("NVIDIA GeForce RTX 5060 Ti", 8, Some("k"), true, [(b, Near), (p, Below), (p, Below), (p, Below)]),
            ("NVIDIA GeForce RTX 4060", 8, Some("k"), true, [(b, Below), (p, Below), (p, Below), (p, Below)]),
            ("NVIDIA GeForce RTX 3080", 10, Some("k"), false, [(q, Near), (b, Near), (p, Below), (p, Below)]),
            ("NVIDIA GeForce RTX 3070", 8, Some("k"), true, [(b, Near), (p, Below), (p, Below), (p, Below)]),
            ("NVIDIA GeForce RTX 2080 Ti", 11, Some("e"), true, [(b, Near), (p, Below), (p, Below), (p, Below)]),
            ("NVIDIA GeForce RTX 2060", 6, Some("e"), true, [(b, Below), (p, Below), (p, Below), (p, Below)]),
            ("AMD Radeon RX 9070 XT", 16, None, false, [(q, Near), (b, Near), (p, Near), (p, Below)]),
            ("AMD Radeon RX 6950 XT", 16, None, true, [(q, Near), (p, Near), (p, Below), (p, Below)]),
            ("AMD Radeon RX 7600", 8, None, true, [(b, Below), (p, Below), (p, Below), (p, Below)]),
        ];
        for (card, gb, model, no_rays, of) in table {
            for (size, (drawn, hope)) in SIZES.into_iter().zip(of) {
                let at = format!("{card}, {gb} GB, {size:?}");
                let plan = plan(&here(card, gb, size)).expect(&at);
                assert_eq!((value(&plan, MODEL), value(&plan, SCALE), plan.hope), (model, Some(drawn), hope), "{at}");
                assert_eq!((value(&plan, RAYS), value(&plan, RECONSTRUCTION)), (no_rays.then_some("off"), None), "{at}");
                assert_eq!((value(&plan, FAR), value(&plan, LEAD)), (Some(SIXTY_SET), model.map(|_| "1")), "{at}");
                // Performance and less stay everywhere, and so does everything that is said outside.
                assert_eq!(value(&super::plan(&Here { scale: Some(0.5), ..here(card, gb, size) }).unwrap(), SCALE), None, "{at}");
                assert!(super::plan(&Here { fixed: ALL.to_vec(), reconstruction: true, ..here(card, gb, size) }).unwrap().rows.is_empty(), "{at}");
            }
        }
        for card in ["NVIDIA GeForce GTX 1660 Ti", "NVIDIA GeForce GTX 1080", "AMD Radeon RX 5700 XT", "AMD Radeon(TM) Graphics", "Intel(R) Arc(TM) B580 Graphics", ""] {
            assert!(plan(&here(card, 8, SIZES[0])).is_none() && !offers(card, Said::On), "{card}");
        }
        // By itself for every RTX, and for a Radeon only where it is asked for.
        for (card, by_itself) in [("NVIDIA GeForce RTX 5060", true), ("NVIDIA GeForce RTX 4070", true), ("NVIDIA GeForce RTX 3060", true), ("NVIDIA GeForce RTX 2070 SUPER", true), ("AMD Radeon RX 9070 XT", false), ("AMD Radeon RX 6600", false)] {
            assert_eq!([Said::ByItself, Said::On, Said::Small].map(|said| offers(card, said)), [by_itself, true, true], "{card}");
        }

        // An RTX 40 or 50 of more than 8 GB at 2560x1440 gets what it gets without the switch, whatever is chosen.
        for card in ["NVIDIA GeForce RTX 4070", "NVIDIA GeForce RTX 4090", "NVIDIA GeForce RTX 5060 Ti", "NVIDIA GeForce RTX 4080 Laptop GPU"] {
            for scale in [None, Some(1.0), Some(0.77), Some(2.0 / 3.0), Some(0.6), Some(0.58), Some(0.5), Some(1.0 / 3.0)] {
                for model in [None, Some(13.0), Some(11.0), Some(5.0)] {
                    for (rays, generates) in [(true, false), (true, true), (false, false), (false, true)] {
                        let plan = plan(&Here { scale, model, rays, generates, ..here(card, 16, SIZES[1]) }).unwrap();
                        let before: Vec<_> = SIXTY.iter().copied().filter(|(variable, _)| !costs_less(variable, scale, model)).collect();
                        assert_eq!(plan.rows, before, "{card}, {scale:?}, {model:?}, rays {rays}, generated {generates}");
                        // So it is with Ray Reconstruction, which goes on as it did.
                        let beside = super::plan(&Here { scale, model, rays, generates, reconstruction: true, ..here(card, 16, SIZES[1]) }).unwrap();
                        assert_eq!((beside.rows, beside.step, beside.beside), (before, BALANCED, rays), "{card}");
                    }
                }
            }
        }

        // Ray Reconstruction goes on where the card has time for it at Performance, and the picture is as much smaller; else it rests.
        let with = |card, gb, size, rests| {
            let plan = plan(&Here { reconstruction: true, rests, ..here(card, gb, size) }).unwrap();
            (value(&plan, SCALE).unwrap(), value(&plan, RECONSTRUCTION), plan.hope)
        };
        assert_eq!(with("NVIDIA GeForce RTX 4070", 12, SIZES[1], false), (b, None, Below));
        assert_eq!(with("NVIDIA GeForce RTX 4070", 12, SIZES[0], false), (b, None, Sixty));
        assert_eq!(with("NVIDIA GeForce RTX 4070", 12, SIZES[1], true), (b, Some("0"), Sixty));
        assert_eq!(with("NVIDIA GeForce RTX 4070", 12, SIZES[2], false), (p, Some("0"), Near));
        assert_eq!(with("NVIDIA GeForce RTX 5080", 16, SIZES[1], false), (b, None, Sixty));
        assert_eq!(with("NVIDIA GeForce RTX 5080", 16, SIZES[3], false), (p, None, Near));
        assert_eq!(with("NVIDIA GeForce RTX 5060 Ti", 8, SIZES[1], false), (p, Some("0"), Below));
        // Without rays it makes no picture, and stays as it is.
        assert_eq!(plan(&Here { reconstruction: true, rays: false, ..here("NVIDIA GeForce RTX 4070", 12, SIZES[1]) }).unwrap().rows, SIXTY);

        // Who had the button before the table keeps the rays and the Ray Reconstruction he chose; an older card's owner never had it.
        assert_eq!(["NVIDIA GeForce RTX 4060", "NVIDIA GeForce RTX 5070", "NVIDIA GeForce RTX 3070"].map(|card| as_promised(card, true, true, false)), [vec![RAYS, RECONSTRUCTION], vec![RAYS, RECONSTRUCTION], vec![]]);
        assert_eq!((as_promised("NVIDIA GeForce RTX 4060", false, true, true), as_promised("NVIDIA GeForce RTX 4060", true, true, true)), (vec![], vec![RAYS]));
        for (card, gb, size) in [("NVIDIA GeForce RTX 5060 Ti", 8, SIZES[1]), ("NVIDIA GeForce RTX 4070", 12, SIZES[2])] {
            let plan = plan(&Here { reconstruction: true, fixed: as_promised(card, true, true, false), ..here(card, gb, size) }).unwrap();
            assert_eq!((value(&plan, RAYS), value(&plan, RECONSTRUCTION), value(&plan, SCALE), plan.beside, plan.hope), (None, None, Some(p), true, Below), "{card}");
        }

        // It never draws more of the width than was chosen, and no more than Balanced beside generated pictures.
        let chosen = |scale, generates| value(&plan(&Here { scale: Some(scale), generates, ..here("NVIDIA GeForce RTX 4070", 12, SIZES[0]) }).unwrap(), SCALE);
        assert_eq!([chosen(0.58, false), chosen(2.0 / 3.0, false), chosen(0.77, false), chosen(1.0, false), chosen(0.77, true)], [None, None, Some(q), Some(q), Some(b)]);
        for (card, gb, model, ..) in table {
            for size in SIZES {
                for part in [1.0, 0.77, 2.0 / 3.0, 0.62, 0.58, 0.55, 0.5, 0.4, 1.0 / 3.0] {
                    let plan = plan(&Here { scale: Some(part), reconstruction: true, ..here(card, gb, size) }).unwrap();
                    let drawn = value(&plan, SCALE).map_or(part, |word| STEPS.iter().find(|s| s.0 == word).unwrap().1);
                    assert!(drawn <= part && drawn <= plan.step, "{card}, {size:?}: {part} is {drawn}");
                    // Model E is never made dearer.
                    let with_e = super::plan(&Here { model: Some(5.0), ..here(card, gb, size) }).unwrap();
                    assert_eq!(value(&with_e, MODEL), None, "{card}, whose own is {model:?}");
                }
            }
        }
        assert_eq!(plan(&Here { generates: true, ..here("NVIDIA GeForce RTX 4070", 12, SIZES[0]) }).unwrap().hope, Near);
        assert_eq!(plan(&Here { rays: false, ..here("AMD Radeon RX 9070 XT", 16, SIZES[0]) }).unwrap().hope, Sixty);

        // It counts by itself, and says words that the settings have.
        assert_eq!([None, Some(""), Some("0"), Some("off"), Some("1"), Some(" Small ")].map(meant), [Said::ByItself, Said::ByItself, Said::Off, Said::Off, Said::On, Said::Small]);
        for (variable, word, number) in [(RAYS, "off", 0.0), (MODEL, "k", 11.0), (MODEL, "e", 5.0), (SCALE, STEPS[0].0, STEPS[0].1), (SCALE, STEPS[1].0, STEPS[1].1), (SCALE, STEPS[2].0, STEPS[2].1)] {
            let setting = xiaohu_native_game::settings::SETTINGS.iter().find(|s| s.env == Some(variable)).unwrap();
            assert_eq!(setting.choices.iter().find(|c| c.text == word).map(|c| c.value), Some(number), "{variable}");
        }
        let texts = ["note", "model", "size", "far", "lead", "rays", "reconstruction", "reconstruction_costs", "hope_yes", "hope_near", "hope_no"].map(|end| format!("look.sixty.{end}"));
        for key in texts.iter().map(String::as_str).chain(["look.start.fps60_clever.about", "advice.fps60.card_clever"]) {
            assert!(i18n::lookup(key).is_some(), "{key}");
        }
    }
}
