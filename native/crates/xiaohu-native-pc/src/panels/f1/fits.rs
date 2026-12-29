//! Whether what the player chooses fits the card's memory: a line beside the rows it hangs on, before the choice is made ([`for_row`]). It warns, and
//! nothing else: no choice is refused and none is changed.
//!
//! What a choice needs is reckoned ([`Wish::needs`]) and not measured, so the line says "about". It counts what the game cannot do without. The textures it
//! only keeps for later fill any card in time and go as soon as something else needs the room: counting them would warn everybody. The numbers are fitted
//! to the logs of three set-ups, as an RTX 4070 and an RTX 5080 wrote them ("used" less "kept", at its highest but for the moments of a change):
//!
//! | | the game drew | needed | reckoned |
//! | --- | --- | --- | --- |
//! | Series S, 1920x1080, rays | 1120x624 | 5.6 to 6.2 GiB | 5.8 |
//! | the same, a picture generated to each | 1120x624 | 5.9 to 6.1 GiB | 6.2 |
//! | Series X, 3840x2160, rays, Ray Reconstruction, sharper textures, generated pictures | 2560x1440 | 10.3 to 10.4 GiB | 10.6 |
//! | the same | 3840x2160 | 13.4 to 15.4 GiB | 14.9 |
//!
//! What was not measured alone is a guess, and marked as one below.
use super::base::core::i18n;
use super::extra::{self, STARTS};
use super::look::Item;
use super::{Pick, State, menu, picture};

const MIB: u64 = 1 << 20;
/// With less than this left over it is close: Windows began to move things out at about so much.
const CLOSE: u64 = 512;

/// What the memory hangs on.
#[derive(Clone, Debug, PartialEq)]
struct Wish {
    /// The picture the engine makes for the window, and the part of its width and height that is drawn.
    out: (u32, u32),
    part: f64,
    series_s: bool,
    rays: bool,
    /// Ray Reconstruction makes the pictures.
    reconstruction: bool,
    /// Pictures generated to each.
    generated: u32,
    sharper: bool,
    /// How many levels textures lack.
    coarser: u32,
    /// How much farther than the game has it textures are fine, all such rows together (0: as the game has it).
    farther: f64,
    /// HDR10 output (16-bit swap chain, post-FX and generated-picture surfaces).
    hdr: bool,
}

impl Wish {
    /// MiB of the card's memory, about.
    fn needs(&self) -> u64 {
        let out = f64::from(self.out.0) * f64::from(self.out.1) / 1e6;
        let drawn = out * self.part * self.part;
        // What is there whatever is chosen: the engine's buffers and heaps, the driver's own, and the pictures of no particular size.
        let mut all = 3742.0;
        // The textures in use. (A level less: a guess.)
        let textures = if self.series_s { 960.0 } else { 1005.0 };
        all += textures * [1.0, 0.5, 0.35][self.coarser.min(2) as usize];
        // The pictures the engine draws into, and what goes with their size.
        all += 120.0 * out + 835.0 * drawn;
        if self.rays {
            all += if self.series_s { 430.0 } else { 744.0 };
        }
        // (A guess: it was never off in the runs that had it.)
        if self.reconstruction {
            all += 107.0 * drawn;
        }
        // (Guess: 16-bit HDR swap chain and display/post-FX targets.)
        if self.hdr {
            all += 50.0 * out;
        }
        if self.generated > 0 {
            // (Each extra generated picture takes four buffered surfaces of W*H*bpp in `screen_generated::Pictures`.)
            let bpp = if self.hdr { 8.0 } else { 4.0 };
            let extra = 4.0 * out * 1e6 * bpp / (MIB as f64);
            all += 225.0 + if self.hdr { 144.0 } else { 72.0 } * out + extra * f64::from(self.generated - 1);
        }
        // (Both guesses. They are small: what the engine streams has a budget of its own, which these do not raise.)
        if self.sharper {
            all += 60.0;
        }
        all += 50.0 * self.farther.clamp(0.0, 6.0);
        all as u64
    }
}

/// What a row would set that is not chosen yet.
#[derive(Clone, Debug, Default)]
pub(super) struct Preview {
    pub(super) series_s: Option<bool>,
    pub(super) opts: Vec<(&'static str, Pick)>,
    /// Rows of [`STARTS`], and the place of the value.
    pub(super) starts: Vec<(usize, usize)>,
}

impl Preview {
    /// What `item` shows and has not set: a preset that waits for Enter, or the value the list is at.
    fn of(s: &State, item: Item, choosing: Option<usize>) -> Preview {
        let mut new = Preview::default();
        match (item, choosing) {
            (Item::Start(i), _) if picture::is_preset(i) => {
                if let Some(&(name, _)) = choosing.or_else(picture::pending).and_then(|at| STARTS[i].values.get(at)) {
                    new = picture::preview(s, name);
                }
            }
            (Item::Console, Some(at)) => new.series_s = Some(at == 1),
            (Item::Start(i), Some(at)) => new.starts.push((i, at)),
            // (The first of the list is the default.)
            (Item::Opt(o), Some(at)) => new.opts.push((s.opts[o].def.key, at.checked_sub(1))),
            _ => {}
        }
        new
    }

    /// The number an option comes to; none: what it is by itself.
    fn value(&self, s: &State, key: &str) -> Option<f64> {
        let opt = s.opts.iter().find(|o| o.def.key == key)?;
        if let Some((_, fixed)) = &opt.env {
            return Some(*fixed);
        }
        let pick = self.opts.iter().find(|(of, _)| *of == key).map_or(opt.wanted, |(_, pick)| *pick);
        let classics = || opt.def.choices.iter().position(|c| Some(c.text) == opt.classic.as_deref());
        pick.or_else(classics).and_then(|i| opt.def.choices.get(i)).map(|c| c.value)
    }

    /// The value of a row of [`STARTS`].
    fn row(&self, s: &State, key: &str) -> &'static str {
        let Some(i) = extra::start(key) else { return "" };
        let at = self.starts.iter().find(|(row, _)| *row == i).map_or_else(|| extra::shown(s, i), |(_, at)| *at);
        STARTS[i].values.get(at).map_or("", |(value, _)| value)
    }

    fn wish(&self, s: &State) -> Wish {
        let series_s = self.series_s.unwrap_or_else(|| menu::series_s(s));
        let consoles = if series_s { (1920, 1080) } else { (3840, 2160) };
        let chosen = match self.value(s, "resolution") {
            Some(size) => super::base::game::settings::size_of(size),
            None if self.series_s.is_some() => consoles,
            None => crate::settings::output().unwrap_or(consoles),
        };
        // (`settings::shape::RESHAPED` puts 4:3 before 3:2, unlike `extra::STARTS`'s list; map by name.)
        let aspect = match self.row(s, "aspect_ratio") {
            "16:10" => 1,
            "21:9" => 2,
            "32:9" => 3,
            "4:3" => 4,
            "3:2" => 5,
            _ => 0,
        };
        let factor = self.row(s, "supersampling").parse::<f64>().unwrap_or(0.0);
        let out = crate::settings::shape::shape(chosen, aspect, factor, series_s).0.output;
        // (0: the engine's own, 1 DLSS, 2 FSR; by itself DLSS where the card has it.)
        let upscaler = self.value(s, "upscaler");
        let part = if upscaler == Some(0.0) { self.scaled(s) } else { self.value(s, "upscaler_mode").unwrap_or_else(crate::render::upscaler::part_unsaid) };
        let rays = self.row(s, "ray_tracing") != "off" && crate::render::card_traces();
        let farther = |o: &super::Opt| {
            let own = o.title.filter(|own| *own > 0.0)?;
            Some((self.value(s, o.def.key)? / own - 1.0).max(0.0))
        };
        Wish {
            out,
            part: part.clamp(0.2, 1.0),
            series_s,
            rays,
            reconstruction: rays && self.row(s, "ray_reconstruction") == "1" && matches!(upscaler, None | Some(1.0)) && crate::render::dlss::there() && crate::render::rr::there().is_ok(),
            generated: if upscaler == Some(0.0) { 0 } else { self.value(s, "frame_generation").map_or(0, |n| n as u32) },
            sharper: self.value(s, "sharper_textures") == Some(1.0),
            coarser: self.value(s, "texture_detail").map_or(0, |less| less.abs() as u32),
            farther: s.opts.iter().filter(|o| is_distance(o.def.key)).filter_map(farther).sum(),
            hdr: self.row(s, "hdr") == "1",
        }
    }

    /// The part the engine's own render scale draws ("2/3").
    fn scaled(&self, s: &State) -> f64 {
        let share = |text: &str| {
            let (a, b) = text.split_once('/')?;
            Some(a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok().filter(|b| *b > 0.0)?)
        };
        let Some(opt) = s.opts.iter().find(|o| o.def.key == "scaling_mode") else { return 1.0 };
        let value = self.value(s, "scaling_mode").or(opt.title);
        value.and_then(|value| opt.def.choices.iter().find(|c| c.value == value)).and_then(|c| share(c.text)).unwrap_or(1.0)
    }
}

fn is_distance(key: &str) -> bool {
    key.starts_with("texture_distance_")
}

/// How it fits, where it does not or hardly does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fit {
    Close,
    Over,
}

/// `room`: what the game may have of the card's memory (0: not known).
fn fit(needs: u64, room: u64) -> Option<Fit> {
    if room == 0 || needs + CLOSE <= room {
        return None;
    }
    Some(if needs > room { Fit::Over } else { Fit::Close })
}

/// What the lightest 6 GB profile reckons (Series S, 1080p, 0.5x, rays off, SDR). On a card where even that does not fit (6 GB), warnings appear only
/// where a choice makes memory use worse than it is now.
fn baseline_small() -> u64 {
    Wish {
        out: (1920, 1080),
        part: 0.5,
        series_s: true,
        rays: false,
        reconstruction: false,
        generated: 0,
        sharper: false,
        coarser: 0,
        farther: 0.0,
        hdr: false,
    }
    .needs()
}

fn for_choice(now: u64, needs: u64, room: u64) -> Option<Fit> {
    let f = fit(needs, room)?;
    if fit(baseline_small(), room).is_some() && needs <= now {
        return None;
    }
    Some(f)
}

fn is_over(now: u64, room: u64) -> bool {
    fit(now, room) == Some(Fit::Over) && (fit(baseline_small(), room).is_none() || now > baseline_small())
}

/// GB as the bar above has them.
fn gb(mib: u64) -> String {
    format!("{:.1}", mib as f64 / 1024.0)
}

fn says(fit: Fit, needs: u64, room: u64) -> String {
    i18n::format(if fit == Fit::Over { "look.fits.over" } else { "look.fits.close" }, &[&gb(needs), &gb(room)])
}

/// MiB of the card's memory the game may have: as Windows says now, else about what it leaves of all.
fn room() -> u64 {
    let now = super::base::gpu::overlay::perf::live().2.map(|(_, room)| room / MIB).filter(|&room| room > 0);
    now.unwrap_or_else(|| crate::render::card_memory_to_be() / MIB * 92 / 100)
}

/// Whether the memory hangs on this row.
fn counts(s: &State, item: Item) -> bool {
    match item {
        Item::Console => true,
        Item::Start(i) => matches!(STARTS[i].key, picture::PRESET | "ray_tracing" | "ray_reconstruction" | "aspect_ratio" | "supersampling" | "hdr"),
        Item::Opt(o) => matches!(s.opts[o].def.key, "resolution" | "upscaler" | "upscaler_mode" | "scaling_mode" | "frame_generation" | "sharper_textures" | "texture_detail")
            || is_distance(s.opts[o].def.key),
        _ => false,
    }
}

/// The line for the row that is picked, by the value it shows (`choosing`: the place the open list is at). None: it fits, or the row has no part in it.
pub(super) fn for_row(s: &State, item: Item, choosing: Option<usize>) -> Option<String> {
    if !counts(s, item) {
        return None;
    }
    let now = Preview::default().wish(s).needs();
    let needs = Preview::of(s, item, choosing).wish(s).needs();
    let room = room();
    for_choice(now, needs, room).map(|fit| says(fit, needs, room))
}

/// For the marks beside the rows: all that is chosen together does not fit.
pub(super) fn over(s: &State) -> bool {
    is_over(Preview::default().wish(s).needs(), room())
}

/// Whether the row gets the mark: one the player can do something about it with. (Else twenty rows had it at once.)
pub(super) fn helps(s: &State, item: Item) -> bool {
    let now = Preview::default();
    match item {
        Item::Start(i) => match STARTS[i].key {
            "ray_tracing" => now.row(s, "ray_tracing") != "off" && crate::render::card_traces(),
            "ray_reconstruction" => now.row(s, "ray_reconstruction") == "1" && now.row(s, "ray_tracing") != "off" && crate::render::card_traces() && crate::render::dlss::there() && crate::render::rr::there().is_ok(),
            "supersampling" => now.row(s, "supersampling") != "0",
            "hdr" => now.row(s, "hdr") == "1",
            _ => false,
        },
        Item::Opt(o) => match s.opts[o].def.key {
            "resolution" | "upscaler_mode" => true,
            "frame_generation" => now.value(s, "frame_generation").is_some_and(|n| n > 0.0),
            "texture_detail" => now.value(s, "texture_detail").is_none_or(|n| n < 2.0),
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs() -> [Wish; 4] {
        let small = Wish { out: (1920, 1080), part: 0.5813, series_s: true, rays: true, reconstruction: false, generated: 0, sharper: false, coarser: 0, farther: 0.0, hdr: false };
        let large = Wish { out: (3840, 2160), part: 2.0 / 3.0, series_s: false, rays: true, reconstruction: true, generated: 1, sharper: true, coarser: 0, farther: 1.0, hdr: false };
        [small.clone(), Wish { generated: 1, ..small }, large.clone(), Wish { part: 1.0, ..large }]
    }

    /// (Used less kept, from the logs of 28 December 2026: the middle of each run and its highest.)
    #[test]
    fn it_reckons_what_the_logs_say_was_needed() {
        for (wish, [middle, highest]) in runs().into_iter().zip([[5751, 6342], [6005, 6216], [10532, 10646], [13731, 15740]]) {
            let needs = wish.needs();
            assert!((middle..=highest + highest / 25).contains(&needs), "{wish:?}: {needs}, {middle} to {highest}");
        }
    }

    #[test]
    fn it_warns_whom_it_happened_to_and_nobody_else() {
        let [small, _, quality, most] = runs().map(|wish| wish.needs());
        // An RTX 5080 with 14,992 MiB for the game: Quality ran for hours, Max stood still.
        assert_eq!([fit(quality, 14_992), fit(most, 14_992)], [None, Some(Fit::Over)]);
        // An RTX 4070 at 1080p, with a screen recorder beside it.
        assert_eq!([fit(small, 11_242), fit(small, 10_136)], [None; 2]);
        // An 8 GB card with the same, and one of 6 GB.
        assert_eq!([fit(small, 7_300), fit(small, 5_200)], [None, Some(Fit::Over)]);
        // A 12 GB card at 4K.
        assert_eq!([fit(quality, 11_242), fit(quality, 10_500)], [Some(Fit::Close), Some(Fit::Over)]);
        // Nobody knows how much there is.
        assert_eq!(fit(most, 0), None);
    }

    #[test]
    fn every_choice_that_costs_memory_counts() {
        let of = runs()[2].clone();
        let less = [
            Wish { out: (2560, 1440), ..of.clone() },
            Wish { part: 0.5, ..of.clone() },
            Wish { series_s: true, ..of.clone() },
            Wish { rays: false, ..of.clone() },
            Wish { reconstruction: false, ..of.clone() },
            Wish { generated: 0, ..of.clone() },
            Wish { sharper: false, ..of.clone() },
            Wish { coarser: 1, ..of.clone() },
            Wish { farther: 0.0, ..of.clone() },
        ];
        for wish in less {
            assert!(wish.needs() < of.needs(), "{wish:?}");
        }
        assert!(Wish { generated: 3, ..of.clone() }.needs() > of.needs());
        assert!(Wish { hdr: true, ..of.clone() }.needs() > of.needs());
        // 4K HDR 6x needs well over 1 GiB more than 4K SDR 6x, and 4K SDR 6x scales with output pixels (~506 MiB over 2x).
        let sdr_6x = Wish { generated: 5, ..of.clone() }.needs();
        let hdr_6x = Wish { generated: 5, hdr: true, ..of.clone() }.needs();
        assert!(sdr_6x >= of.needs() + 500 && hdr_6x >= sdr_6x + 1_024, "2x={} 6x={sdr_6x} hdr6x={hdr_6x}", of.needs());
        // However far a row goes: the engine's own budget holds what is streamed.
        assert_eq!(Wish { farther: 99.0, ..of.clone() }.needs(), Wish { farther: 6.0, ..of }.needs());
    }

    #[test]
    fn a_six_gb_card_warns_only_when_a_choice_makes_it_worse() {
        let base = baseline_small();
        let room_6gb = 5_200;
        let room_8gb = 7_300;
        // Browsing rows or picking the same / a lighter option on 6 GB gives no warning.
        assert_eq!(for_choice(base, base, room_6gb), None);
        assert_eq!(for_choice(base + 400, base, room_6gb), None);
        // Raising memory use above now on 6 GB warns.
        assert_eq!(for_choice(base, base + 400, room_6gb), Some(Fit::Over));
        // Row tags stay off on 6 GB defaults, and appear once settings rise above baseline.
        assert!(!is_over(base, room_6gb) && is_over(base + 400, room_6gb));
        // 8 GB and larger cards keep ordinary fit behavior (no suppression when already over).
        assert_eq!(for_choice(8_000, 8_000, room_8gb), Some(Fit::Over));
        assert!(is_over(8_000, room_8gb));
        // Supersampling respects shape() limits (4K + 2x stays 4K, 1440p + 32:9 widens to 5120x1440).
        assert_eq!(crate::settings::shape::shape((3840, 2160), 0, 2.0, false).0.output, (3840, 2160));
        assert_eq!(crate::settings::shape::shape((2560, 1440), 3, 0.0, false).0.output, (5120, 1440));
    }

    #[test]
    fn the_line_says_about_and_has_both_numbers() {
        i18n::initialize(Some("en"));
        for fit in [Fit::Over, Fit::Close] {
            let line = says(fit, 15_227, 14_992);
            assert!(line.contains("about 14.9 GB") && line.contains("14.6"), "{line}");
        }
    }
}
