//! What the fps line and the whole panel say, row by row: Classic's words in Classic's places (its `overlay/perf.rs`).
use super::super::brand::grid::{Band, Panel, Row, Span, Tone};
use super::super::brand::{ink, version};
use super::super::f1::i18n;
use super::super::figures::Figures;
use super::look::{Look, Part};
use super::{ENOUGH, Facts, HELD, MARK, temps};
use crate::render;
use crate::render::rr::State;
#[cfg(test)]
use crate::render::slow::On;

/// The whole panel's width in letters, and how many bars its graph has.
const COLUMNS: u16 = 30;
pub(super) const GRAPH: usize = COLUMNS as usize * 4;
/// Parts of the card's memory smaller than this stand together.
const LEAST: u64 = 64 << 20;

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span { column, text: text.into(), tone }
}

fn wide(text: &str) -> u16 {
    i18n::display_width(text) as u16
}

fn right(text: impl Into<String>, tone: Tone) -> Span {
    let text = text.into();
    span(COLUMNS.saturating_sub(wide(&text)), text, tone)
}

fn line(label: &str, value: impl Into<String>, tone: Tone) -> Row {
    Row { band: Band::Plain, spans: vec![span(0, label, Tone::Dim), right(value, tone)] }
}

fn gb(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1 << 30)
}

fn size(bytes: u64) -> String {
    if bytes >= 1 << 30 { format!("{:.1} GB", gb(bytes)) } else { format!("{} MB", bytes >> 20) }
}

/// What may end the game soon: Windows has hardly any memory left to give, or what the card borrows of the PC's is nearly all it may.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Short {
    /// Bytes that Windows can still promise.
    pub(super) left: Option<u64>,
    /// Borrowed, and what may be.
    pub(super) shared: Option<[u64; 2]>,
}

impl Short {
    pub(super) fn now() -> Short {
        Short { left: super::Memory::left(), shared: render::figures::memory().map(|[_, beside]| beside) }
    }

    /// (Of a hundred.)
    fn part(&self) -> Option<u64> {
        self.shared.filter(|&[_, may]| may > 0).map(|[has, may]| (u128::from(has) * 100 / u128::from(may)).min(999) as u64)
    }

    fn tone(&self) -> Tone {
        match self.part() {
            Some(95..) => Tone::Rgb(ink::RED),
            Some(90..) => Tone::Warn,
            _ => Tone::Value,
        }
    }

    fn lines(&self) -> Vec<(String, Tone)> {
        let mut out = Vec::new();
        if let Some(left) = self.left.filter(|&left| left < 2 << 30) {
            out.push((format!("! LOW COMMIT: {:.1} GB LEFT", gb(left)), Tone::Rgb(ink::RED)));
        }
        if let (Some(part @ 90..), Some([has, may])) = (self.part(), self.shared) {
            out.push((format!("! SHARED GPU {part}% {:.1}/{:.1}G", gb(has), gb(may)), self.tone()));
        }
        if !out.is_empty() {
            out.push(("Close apps; sys pagefile".to_owned(), Tone::Warn));
            out.push(("& ~30 GB free disk space".to_owned(), Tone::Dim));
        }
        out
    }
}

/// The fps line: "FPS: 54.3 | FG DLSS: 108.7", with who generates. `detail`: how long a frame takes too, and the slowest hundredth (`slow`, milliseconds).
pub(super) fn pill(numbers: &Figures, detail: bool, slow: Option<f32>, short: &Short) -> Panel {
    let rate = |ms: f32| format!("{:.1}", 1000.0 / ms.max(0.001));
    let mut spans = Vec::new();
    let mut at = 0;
    // (A label, a place, its number; three places to the next.)
    let mut pair = |label: &str, number: String, tones: [Tone; 2]| {
        let from = if at == 0 { 0 } else { at + 3 };
        spans.push(span(from, label, tones[0]));
        at = from + wide(label) + 1;
        spans.push(span(at, number.clone(), tones[1]));
        at += wide(&number);
    };
    pair("FPS:", numbers.frame.map_or("-".into(), rate), [Tone::Dim, Tone::Heading]);
    if let Some(shown) = numbers.shown {
        let label = numbers.by.map_or("FG:".to_owned(), |by| format!("FG {by}:"));
        pair(&label, format!("{shown:.1}"), [Tone::Rgb(ink::FG), Tone::Rgb(ink::FG_VALUE)]);
    }
    if let Some(ms) = numbers.frame.filter(|_| detail) {
        pair("MS:", format!("{ms:.1}"), [Tone::Dim, Tone::Text]);
    }
    if let Some(ms) = slow.filter(|_| detail) {
        pair("1%:", rate(ms), [Tone::Dim, Tone::Text]);
    }
    let mut columns = at.max(10);
    let mut rows = vec![Row { band: Band::Pill, spans }];
    for (text, tone) in short.lines() {
        columns = columns.max(wide(&text));
        rows.push(Row { band: Band::Plain, spans: vec![span(0, text, tone)] });
    }
    Panel { columns, rows }
}

fn rate_and_time(ms: f32) -> String {
    let time = if ms < 99.95 { format!("{ms:.1}") } else { format!("{ms:.0}") };
    format!("{:>3.0} fps {time:>6} ms", 1000.0 / ms.max(0.001))
}

/// What stands behind the upscaler's name of Ray Reconstruction, and whether something of it is missing. (The menu says why.)
fn reconstruction(state: &State) -> (&'static str, bool) {
    match state {
        State::Off => ("", false),
        State::Waits => (" + RR waits", false),
        State::Makes => (" + RR", false),
        State::Filtered { next: true } => (" + RR (restart)", true),
        State::Filtered { next: false } => (" + RR (filtered)", true),
        State::Not(_) => (", no RR", true),
    }
}

impl Facts {
    pub(super) fn panel(&self, look: &Look) -> Panel {
        let mut rows = vec![Row { band: Band::Section, spans: vec![span(1, "XIAOHU // PERF", Tone::Value), right(version(), Tone::Dim)] }];
        if look.has(Part::Fps) {
            rows.push(self.head());
        }
        if look.has(Part::Graphs) && !self.numbers.last.is_empty() {
            rows.push(self.graph());
        }
        if look.has(Part::Fps) {
            self.lows(&mut rows);
        }
        if look.has(Part::Gpu) {
            rows.extend(self.numbers.card.map(|busy| line(i18n::text("perf.gpu"), format!("{busy:.0}%"), Tone::Value)));
            rows.extend(self.lanes.map(|lanes| line("PCIe lanes", format!("only {lanes}"), Tone::Warn)));
        }
        if let Some((value, heat)) = self.warm.as_ref().filter(|_| look.has(Part::Warm)) {
            let tone = match heat {
                temps::Heat::Waiting => Tone::Dim,
                temps::Heat::Normal => Tone::Value,
                temps::Heat::Hot => Tone::Warn,
            };
            rows.push(line(i18n::text("perf.gpu_temp"), value.as_str(), tone));
        }
        if look.has(Part::Cpu)
            && let Some([game, all]) = self.numbers.processor
        {
            rows.push(line("CPU", format!("game {game:.0}%  PC {all:.0}%"), if all >= 90.0 { Tone::Warn } else { Tone::Value }));
        }
        let short = Short { left: self.memory.map(|m| m.left), shared: self.card.map(|[_, beside]| beside) };
        if look.has(Part::Memory) {
            rows.extend(self.memory.map(|m| line(i18n::text("perf.commit"), format!("{:.1} GB", gb(m.committed)), Tone::Value)));
            self.card_memory(&mut rows, look.has(Part::Graphs), &short);
        }
        for (i, (text, tone)) in short.lines().into_iter().enumerate() {
            rows.push(Row { band: if i == 0 { Band::Notice } else { Band::Plain }, spans: vec![span(0, text, tone)] });
        }
        if look.has(Part::Cpu) {
            rows.push(line(i18n::text("perf.pipelines"), self.pipelines.to_string(), Tone::Value));
            if self.numbers.waiting > 0 {
                rows.push(line(i18n::text("perf.compiling"), self.numbers.waiting.to_string(), Tone::Warn));
            }
        }
        self.more(&mut rows, look);
        Panel { columns: COLUMNS, rows }
    }

    /// The frame rate in large figures, the one with generated frames behind it, and how long a frame takes.
    fn head(&self) -> Row {
        let mut spans = Vec::new();
        let Some(ms) = self.numbers.frame else {
            return Row { band: Band::Head, spans: vec![span(0, "-", Tone::Dim), span(3, "fps", Tone::Dim)] };
        };
        let rate = format!("{:.0}", 1000.0 / ms.max(0.001));
        let mut after = wide(&rate) * 2 + 1;
        spans.push(span(0, rate, Tone::Heading));
        if let Some(shown) = self.numbers.shown {
            let shown = format!("({shown:.0})");
            let width = wide(&shown);
            spans.push(span(after, shown, Tone::Rgb(ink::LIVE)));
            after += width + 1;
        }
        spans.push(span(after, "fps", Tone::Dim));
        spans.push(right(format!("{ms:.1} ms"), Tone::Value));
        Row { band: Band::Head, spans }
    }

    /// The last frames, each a bar as high as it was long; those that took half as long again as the usual one stand out.
    fn graph(&self) -> Row {
        let last = &self.numbers.last[self.numbers.last.len().saturating_sub(GRAPH)..];
        let mut sorted = last.to_vec();
        sorted.sort_by(f32::total_cmp);
        let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
        let top = sorted.last().copied().unwrap_or(0.0).max(1000.0 / 30.0);
        let bar = |&ms: &f32| ((ms / top * 255.0).clamp(0.0, 255.0) as u8, if ms > 1.5 * median { Tone::Warn } else { Tone::Value });
        Row { band: Band::Bars(last.iter().map(bar).collect()), spans: Vec::new() }
    }

    fn lows(&self, rows: &mut Vec<Row>) {
        let known = self.numbers.slow.filter(|_| self.numbers.last.len() >= ENOUGH);
        for (i, key) in ["perf.1pct_low", "perf.01pct_low", "perf.longest"].into_iter().enumerate() {
            let value = known.map_or("-".into(), |slow| rate_and_time(slow[i]));
            rows.push(line(i18n::text(key), value, if known.is_some() && i < 2 { Tone::Value } else { Tone::Dim }));
        }
        // (More were asked for than the card or its driver makes.)
        match (self.numbers.less, self.numbers.by) {
            (Some([asked, shown]), by) => rows.push(line(i18n::text("perf.frame_gen"), format!("{shown}x of {asked}x{}", by.map_or(String::new(), |by| format!(" {by}"))), Tone::Warn)),
            (None, Some(by)) => rows.push(line(i18n::text("perf.frame_gen"), by.to_owned(), Tone::Value)),
            (None, None) => {}
        }
    }

    /// The card's memory: what the game has and may have, what is left, and with `meters` what it is for.
    fn card_memory(&self, rows: &mut Vec<Row>, meters: bool, short: &Short) {
        let Some([[used, given], [shared, may]]) = self.card else { return };
        // (What only stays for later goes as soon as anything needs the room: with it alone the card is not full.)
        let tone = if given > 0 && used.saturating_sub(self.kept.later) > given { Tone::Warn } else { Tone::Value };
        if given == 0 {
            rows.push(line(i18n::text("perf.vram"), format!("{:.1} GB", gb(used)), Tone::Value));
        } else {
            rows.push(line(i18n::text("perf.vram"), format!("{:.1} / {:.1} GB", gb(used), gb(given)), tone));
            let left = (i128::from(given) - i128::from(used)) >> 20;
            rows.push(line(i18n::text("perf.budget_left"), format!("{left} MB"), tone));
        }
        let kept = &self.kept;
        let mut parts = vec![
            ("files' textures", kept.files, ink::POOL_FILES),
            ("kept for later", kept.later, ink::POOL_LATER),
            ("drawn textures", kept.drawn, ink::POOL_DRAWN),
            ("buffers", kept.buffers, ink::POOL_BUFFERS),
            ("ray structures", kept.rays, ink::POOL_RAYS),
            ("upscaler & FG", kept.upscaler, ink::POOL_UPSCALER),
            ("screen & views", kept.screen_views, ink::POOL_SCREEN),
            (i18n::text("perf.heaps_free"), kept.free, ink::POOL_FREE),
        ];
        let named: u64 = parts.iter().map(|p| p.1).sum();
        if meters && named > 0 {
            parts.push(("driver & shaders", used.saturating_sub(named), ink::POOL_UNNAMED));
            parts.sort_by_key(|p| std::cmp::Reverse(p.1));
            let whole = given.max(used).max(named).max(1);
            let share = |bytes: u64| (u128::from(bytes) * u128::from(u16::MAX) / u128::from(whole)) as u16;
            let meter = |parts: Vec<(u16, [u8; 3])>, mark, thick| Row { band: Band::Meter { parts, mark, thick }, spans: Vec::new() };
            rows.push(meter(parts.iter().map(|p| (share(p.1), p.2)).collect(), Some(share(given)), 4));
            let small: u64 = parts.iter().filter(|p| p.1 < LEAST).map(|p| p.1).sum();
            parts.retain(|p| p.1 >= LEAST);
            if small > 0 {
                parts.push((i18n::text("perf.smaller_pools"), small, ink::POOL_OTHER));
            }
            for (name, bytes, colour) in parts {
                rows.push(Row { band: Band::Plain, spans: vec![span(0, name, Tone::Rgb(colour)), right(size(bytes), Tone::Text)] });
                rows.push(meter(vec![(share(bytes), colour)], None, 2));
            }
        }
        if shared >= 1 << 29 || short.part().is_some_and(|part| part >= 90) {
            rows.push(line(i18n::text("perf.shared"), format!("{:.1} / {:.1} GB", gb(shared), gb(may)), short.tone()));
        }
    }

    /// What only this engine knows.
    fn more(&self, rows: &mut Vec<Row>, look: &Look) {
        let mut part = |lines: Vec<Row>| {
            if !lines.is_empty() {
                rows.push(Row { band: Band::Rule, spans: Vec::new() });
                rows.extend(lines);
            }
        };
        if look.has(Part::Game) {
            part(vec![
                line(i18n::text("perf.console"), self.model.trim_start_matches("Xbox "), Tone::Text),
                line(i18n::text("perf.build"), self.build.chars().take(20).collect::<String>(), Tone::Dim),
            ]);
        }
        if look.has(Part::Picture) {
            part(self.picture());
            part(self.held());
        }
        if look.has(Part::Memory) && look.has(Part::Picture) {
            part(self.host_cache());
        }
        if look.has(Part::Specs) {
            part(self.specs.iter().map(|text| Row { band: Band::Plain, spans: vec![span(0, text.as_str(), Tone::Dim)] }).collect());
        }
        if look.has(Part::Cost) {
            part(vec![line(i18n::text("perf.panel_cost"), i18n::format("perf.cost_value", &[&format!("{:.0}", self.cost)]), Tone::Dim)]);
        }
    }

    fn picture(&self) -> Vec<Row> {
        let across = |[w, h]: [u32; 2]| format!("{w} x {h}");
        let on = |on: bool| if on { Tone::Value } else { Tone::Dim };
        let mut rows = Vec::new();
        rows.extend(self.made.upscaler.map(|(_, drawn)| line(i18n::text("perf.scene"), across(drawn), Tone::Text)));
        rows.push(line(i18n::text("perf.output"), across(self.made.output) + if self.made.hdr { " HDR" } else { "" }, Tone::Text));
        if self.made.output != self.size {
            rows.push(line(i18n::text("perf.window"), across(self.size), Tone::Dim));
        }
        let (rays, missing) = reconstruction(&self.made.reconstruction);
        let upscaler_text = match (self.made.upscaler, &self.made.fsr_version) {
            (Some((name, _)), Some(ver)) if name.eq_ignore_ascii_case("fsr") => format!("FSR {ver}{rays}"),
            (Some((name, _)), _) => format!("{name}{rays}"),
            (None, _) => format!("{}{rays}", i18n::text("perf.upscaler.own")),
        };
        rows.push(line(i18n::text("perf.upscaler"), upscaler_text, if missing { Tone::Warn } else { on(self.made.upscaler.is_some()) }));
        if let Some(ver) = &self.made.fg_version {
            rows.push(line("Frame Gen", format!("FSR {ver}"), Tone::Value));
        }
        if self.made.reflex == 0
            && let Some(state) = self.made.antilag2
        {
            rows.push(line("Anti-Lag 2", state, on(state == "ON")));
        } else {
            let reflex = [i18n::text("perf.off"), i18n::text("perf.on"), i18n::text("perf.reflex.boost"), "rests (XeSS)"][usize::from(self.made.reflex.min(render::reflex::RESTING))];
            rows.push(line(i18n::text("perf.reflex"), reflex, on(self.made.reflex > 0)));
        }
        let rays = i18n::text(if self.made.rays { "perf.ray_tracing.hardware" } else { "perf.off" });
        rows.push(line(i18n::text("perf.ray_tracing"), rays, on(self.made.rays)));
        rows
    }

    /// What held the frames up: a bar as long as a frame and a half at thirty a second, or as all of it, and a line for each kind.
    fn held(&self) -> Vec<Row> {
        let Some(each) = &self.each else { return Vec::new() };
        let mut rows = vec![
            line(i18n::text("perf.draws"), format!("{:.0}", each.draws), Tone::Text),
            line(i18n::text("perf.dropped"), format!("{:.0}", each.late), if each.late >= 1.0 { Tone::Warn } else { Tone::Text }),
        ];
        // (With Reflex on the wait for the card is there, before a frame begins.)
        rows.extend(self.reflex.map(|ms| line("Reflex waits", format!("{ms:.1} ms"), Tone::Text)));
        let mut all: Vec<(&str, u64)> = HELD.iter().map(|&(on, name)| (name, each.held[on as usize].round() as u64)).collect();
        all.sort_by_key(|&(_, us)| std::cmp::Reverse(us));
        let sum: u64 = all.iter().map(|&(_, us)| us).sum();
        let time = |us: u64| format!("{:.1} ms", us as f64 / 1000.0);
        rows.push(line("held up, all threads", time(sum), Tone::Value));
        let whole = sum.max(MARK * 3 / 2);
        let share = |us: u64| (us * u64::from(u16::MAX) / whole) as u16;
        rows.push(Row { band: Band::Meter { parts: vec![(share(sum), ink::VALUE)], mark: Some(share(MARK)), thick: 4 }, spans: Vec::new() });
        rows.extend(all.iter().filter(|&&(_, us)| us >= 50).map(|&(name, us)| line(name, time(us), Tone::Text)));
        rows
    }

    /// What of the card's textures waits in the PC's memory.
    fn host_cache(&self) -> Vec<Row> {
        let cache = render::host_cache::stats();
        if cache.limit == 0 && cache.used == 0 && cache.entries == 0 {
            return Vec::new();
        }
        let mut rows = vec![
            line("RAM cache", format!("{:.2} / {:.2} GB", gb(cache.used), gb(cache.limit)), if cache.errors > 0 { Tone::Warn } else { Tone::Text }),
            line("cache saved", format!("{}, {} times", size(cache.saved), cache.restores), Tone::Dim),
        ];
        if cache.errors > 0 {
            rows.push(line("cache errors", cache.errors.to_string(), Tone::Warn));
        }
        if cache.captures > 0 || cache.expired > 0 {
            rows.push(line("cache kept", format!("{} in, {} gone", cache.captures, cache.expired), Tone::Dim));
        }
        // (Windows counts it as the card's all the same: without this row a slow card looks as if it had room.)
        let strayed = render::strayed::bytes();
        if strayed >= render::strayed::WORTH_A_WORD {
            rows.push(line("moved out", size(strayed), Tone::Warn));
        }
        rows
    }

    /// How long a kind of it took for each frame, for tests.
    #[cfg(test)]
    pub(super) fn held_by(&self, on: On) -> f32 {
        self.each.map_or(0.0, |each| each.held[on as usize])
    }
}
