//! F1's first page: about eight rows that ask for a result ("Sharper or faster", "Real light and reflections"), with the technical word small beside it and one
//! sentence of what one gains and gives up. The rows are those of the other pages, by other names: nothing here keeps a value, and whatever is changed goes the
//! way the row of the other page goes ([`real`]). "All settings" leads to the pages as they always were.
//!
//! The names are the new launcher's (`launcher.new.*` in the launcher's `locales`), in every language.
use super::*;
use crate::panels::f1::base::core::i18n;
use crate::panels::f1::base::sixty_own;
use crate::panels::f1::{extra, picture, render_scale};

/// The page's key among the tabs, where it is the first.
pub(super) const FRONT: &str = "look.tab.front";
/// Where "All settings" leads: the first of the pages behind it, Quick Settings.
pub(super) const BEHIND: usize = 1;
/// The row that says which page F1 opens on, and its value for the one that was open last.
const OPENS: &str = "menu_opens";
const LAST: &str = "last";

/// What "Sharper or faster" can be: the percents of the render scale, and their words.
const SHARP: [(u32, &str); 3] = [(67, "sharper"), (58, "balanced"), (50, "faster")];

/// A cost in frames a second, beside a row while it has it. **Only what was measured stands here**, and from 5 % to 15 % of the frames is "some". All on an
/// RTX 4070 at 2560x1440 but for the Radeon:
/// - Sharper (67 %) against Balanced: 1.7 ms of a frame of 18 to 19 (30 December 2026, K2.md).
/// - Rays: 52.7 against 56.3 frames a second, a frame 1.2 ms longer (GPU-NOW.md, one run each); 1.5 ms (F22-13.md); an RX 6950 XT 52.1 against 57.4 (F-N7.md).
///
/// Not here: Reflex (its difference is within the error, RESULTS.md), and generated frames, which take 53 drawn frames to 44 and show 88: one word of fps would
/// say the wrong thing of them, so their sentence says it.
const SOME: &str = "look.front.cost.some";

/// One thing to choose: its name, a line on what it is, and the choice of the setting it stands for.
struct Choice {
    name: String,
    says: String,
    pick: crate::panels::f1::Pick,
}

/// The page opens, unless the player wants the one he left.
pub(in crate::panels::f1) fn opened(s: &mut State) {
    if menu::value(s, OPENS).is_some_and(|value| value.trim() == LAST) {
        return;
    }
    let place = &mut s.menu.look;
    place.tab = 0;
    place.screen = false;
    place.search = None;
    place.top = None;
    if let Some(row) = place.row.first_mut() {
        *row = 0;
    }
}

/// The page, or the one of the screen behind it.
pub(super) fn tab(s: &State) -> Tab {
    let option = |key: &str| s.opts.iter().position(|o| o.def.key == key).map(Item::Opt);
    let start = |key: &str| extra::start(key).map(Item::Start);
    let (title, items) = if s.menu.look.screen {
        ("look.front.screen.label", vec![option("resolution"), start("hdr"), option("frame_rate"), Some(Item::ToFront)])
    } else {
        let rows = vec![
            Some(Item::Tune),
            start("fps60"),
            start(crate::panels::f1::base::extra_fps::ROW),
            option("upscaler_mode").map(|_| Item::Sharp),
            option("upscaler").map(|_| Item::Way),
            start("ray_tracing").map(|_| Item::Rays),
            option("frame_generation"),
            // (It does nothing on another maker's card. The other page keeps the row and says so.)
            option("reflex").filter(|_| crate::panels::f1::base::begin::nvidia_draws()),
            Some(Item::Screen),
            Some(Item::AllSettings),
        ];
        ("", rows)
    };
    Tab { name: FRONT, sections: vec![Section { title, items: items.into_iter().flatten().collect() }] }
}

/// The row of the other pages that one of the page's own rows stands for. None: it stands for none, or is that row itself.
pub(in crate::panels::f1) fn real(s: &State, item: Item) -> Option<Item> {
    let option = |key: &str| s.opts.iter().position(|o| o.def.key == key).map(Item::Opt);
    match item {
        Item::Sharp => option("upscaler_mode"),
        Item::Way => option("upscaler"),
        Item::Rays => extra::start("ray_tracing").map(Item::Start),
        _ => None,
    }
}

/// The row's word in the texts.
fn word(s: &State, item: Item) -> Option<&'static str> {
    Some(match item {
        Item::Tune => "tune",
        Item::Sharp => "sharp",
        Item::Way => "way",
        Item::Rays => "rays",
        Item::Screen => "screen",
        Item::AllSettings => "all",
        Item::ToFront => "back",
        Item::Start(i) => match extra::STARTS[i].key {
            "fps60" => "sixty",
            "extra_fps" => "extra",
            "hdr" => "hdr",
            _ => return None,
        },
        Item::Opt(o) => match s.opts[o].def.key {
            "frame_generation" => "motion",
            "reflex" => "reaction",
            "resolution" => "size",
            "frame_rate" => "limit",
            _ => return None,
        },
        _ => return None,
    })
}

fn text(word: &str, what: &str) -> Option<&'static str> {
    i18n::lookup(&format!("look.front.{word}.{what}"))
}

/// The row's name on this page.
pub(super) fn label(s: &State, item: Item) -> String {
    match item {
        Item::Way => says_what_it_uses(s),
        _ => word(s, item).and_then(|word| text(word, "label")).unwrap_or_default().to_owned(),
    }
}

/// The names a row of another page has on this one, for the search.
pub(super) fn also(s: &State, item: Item) -> String {
    let word = match item {
        Item::Opt(o) if s.opts[o].def.key == "upscaler_mode" => Some("sharp"),
        Item::Start(i) if extra::STARTS[i].key == "ray_tracing" => Some("rays"),
        _ => word(s, item),
    };
    word.map(|word| ["label", "tech"].map(|what| text(word, what).unwrap_or_default()).join(" ")).unwrap_or_default()
}

/// "RTX 4070" of "NVIDIA GeForce RTX 4070".
fn short(card: &str) -> String {
    const LEFT_OUT: [&str; 7] = ["NVIDIA", "GeForce", "AMD", "Radeon", "Intel", "Graphics", "GPU"];
    let plain = card.replace("(R)", "").replace("(TM)", "");
    let words: Vec<&str> = plain.split_whitespace().filter(|word| !LEFT_OUT.contains(word)).collect();
    if words.is_empty() { card.trim().to_owned() } else { words.join(" ") }
}

fn card() -> String {
    crate::render::card_name().filter(|name| !name.trim().is_empty()).map_or_else(|| t("look.front.card").to_owned(), |name| short(&name))
}

/// "Uses DLSS, the best one for your RTX 4070".
fn says_what_it_uses(s: &State) -> String {
    let Some((all, at)) = choices(s, Item::Way) else { return String::new() };
    // (The last is the game's own way, and there is a best one only where there is another.)
    let (best, own) = (&all[0].name, all.len() - 1);
    // (Nothing is the best for a card that could have DLSS and has not got it: what is wrong is said instead.)
    if let Some(says) = crate::render::upscaler::dlss_is_kept_away().and_then(|why| text("way", why)) {
        let used = if at == own { t("advice.dlss.own") } else { all[at].name.as_str() };
        return says.replace("{0}", used);
    }
    if own == 0 {
        t("look.front.way.only").to_owned()
    } else if at == own {
        i18n::format("look.front.way.none", &[&card(), best])
    } else if at == 0 {
        i18n::format("look.front.way.uses", &[best, &card()])
    } else {
        i18n::format("look.front.way.other", &[&all[at].name, &card(), best])
    }
}

/// The percent that is drawn now.
fn percent(s: &State, o: usize) -> u32 {
    render_scale::percent(render_scale::shown_part(s, o))
}

/// What "Sharper or faster" or "Change" offers, and which it is now. Of the upscalers only those that work here, the best first, and the game's own way last.
fn choices(s: &State, item: Item) -> Option<(Vec<Choice>, usize)> {
    let Some(Item::Opt(o)) = real(s, item) else { return None };
    let opt = &s.opts[o];
    if item == Item::Sharp {
        let of = |(percent, word): (u32, &str)| Choice {
            name: text("sharp", word).unwrap_or_default().to_owned(),
            says: text("sharp", &format!("{word}.says")).unwrap_or_default().to_owned(),
            pick: render_scale::pick(opt.def, percent),
        };
        let mut all: Vec<Choice> = SHARP.into_iter().map(of).collect();
        let now = percent(s, o);
        let at = SHARP.iter().position(|(percent, _)| *percent == now).unwrap_or_else(|| {
            // (Chosen on another page, or what "60 fps" gives it, which is nobody's own choice: it is shown as what it is.)
            let (name, says) = if opt.env.is_some() {
                (format!("{now} %"), t("look.sixty.row_held"))
            } else {
                (i18n::format("look.front.sharp.own", &[&now]), t("look.front.sharp.own.says"))
            };
            all.push(Choice { name, says: says.to_owned(), pick: opt.wanted });
            all.len() - 1
        });
        return Some((all, at));
    }
    let numbers: Vec<f64> = crate::render::upscaler::to_be_had().into_iter().map(f64::from).chain([0.0]).collect();
    let kept_away = crate::render::upscaler::dlss_is_kept_away().is_some();
    let of = |(at, &number): (usize, &f64)| {
        let word = match number as u32 {
            1 => "dlss",
            2 if at == 0 && !kept_away => "fsr_best",
            2 => "fsr",
            _ => "off",
        };
        let name = match number as u32 {
            1 => "DLSS".to_owned(),
            2 => "FSR".to_owned(),
            _ => t("look.front.off").to_owned(),
        };
        let pick = opt.def.choices.iter().position(|c| (c.value - number).abs() < 1e-4);
        Choice { name, says: text("way", word).unwrap_or_default().to_owned(), pick }
    };
    let all = numbers.iter().enumerate().map(of).collect();
    // (Nobody's choice is the best there is; one that is not to be had leaves the game's own way: `render/upscaler.rs`.)
    let classics = || super::super::parse(opt.def, opt.classic.as_deref()?).flatten().map(|i| opt.def.choices[i].value);
    let at = value_of(opt).or_else(classics).map_or(0, |is| numbers.iter().position(|n| (n - is).abs() < 1e-4).unwrap_or(numbers.len() - 1));
    Some((all, at))
}

fn rays_are_on(s: &State, i: usize) -> bool {
    // (The setting says "hardware" by itself on a card that cannot, and the game runs without them.)
    crate::render::card_traces() && extra::STARTS[i].values[extra::shown(s, i)].0 != "off"
}

/// Why one of the page's own rows cannot be changed, as the row it stands for says it.
fn held(s: &State, item: Item) -> Option<String> {
    match real(s, item)? {
        Item::Opt(o) => match fixed_by(s, o) {
            Some(var) => Some(i18n::format("menu.note.fixed_by_env", &[&var])),
            None => unused(s, &s.opts[o]).then(|| t("look.res.needs_upscaler").to_owned()),
        },
        Item::Start(_) if !crate::render::card_traces() => text("rays", "none").map(str::to_owned),
        Item::Start(i) => {
            let variable = sixty_own::variable_of(extra::STARTS[i].key);
            if extra::fixed(i) && !variable.is_some_and(sixty_own::gives_way) {
                return Some(variable.and_then(|variable| sixty_own::note(s, variable)).unwrap_or_else(|| t("look.start.fixed").to_owned()));
            }
            waiting(s, i).map(|why| t(why).to_owned())
        }
        _ => None,
    }
}

/// How many values one of the page's own rows has, and the one it has now (as `values_of` counts them).
pub(in crate::panels::f1) fn values(s: &State, item: Item) -> Option<(usize, usize)> {
    if held(s, item).is_some() {
        return None;
    }
    match real(s, item)? {
        Item::Start(i) => Some((2, usize::from(rays_are_on(s, i)))),
        _ => choices(s, item).map(|(all, at)| (all.len(), at)),
    }
}

/// One of the page's own rows given its value `to`, in the way the row it stands for gets it.
pub(super) fn set(s: &mut State, item: Item, to: usize) {
    let Some(real) = real(s, item) else { return };
    match real {
        Item::Start(i) => {
            let word = if to == 0 { "off" } else { "hardware" };
            let Some(at) = extra::STARTS[i].values.iter().position(|(value, _)| *value == word) else { return };
            if rays_are_on(s, i) == (to != 0) {
                return;
            }
            sixty_own::by_hand(s, real);
            if extra::current(s, i) != at {
                extra::pick(s, i, at);
                picture::after_set(extra::STARTS[i].key, word);
            }
        }
        Item::Opt(o) => {
            let Some((all, now)) = choices(s, item) else { return };
            let Some(choice) = all.get(to).filter(|_| to != now) else { return };
            sixty_own::by_hand(s, real);
            menu::change(s, o, choice.pick);
        }
        _ => {}
    }
}

/// One of the page's own rows back to what it is by itself.
fn reset(s: &mut State, real: Item) {
    sixty_own::by_hand(s, real);
    match real {
        Item::Opt(o) => menu::change(s, o, None),
        Item::Start(i) => {
            if !extra::clear(s, i) {
                extra::pick(s, i, 0);
            }
        }
        _ => {}
    }
}

/// The neighbour of one of the three, round at the ends. None from a percent that is none of them: one press must not take the player's own away, for nothing on
/// this page would bring it back.
fn neighbour(at: usize, back: bool) -> Option<usize> {
    let n = SHARP.len();
    (at < n).then_some(if back { (at + n - 1) % n } else { (at + 1) % n })
}

/// Whether the row shows a value that its steps do not reach: a press opens its list then, and nothing changes before something is picked there.
pub(super) fn only_lists(s: &State, item: Item) -> bool {
    match item {
        Item::Way => true,
        Item::Sharp => values(s, item).is_some_and(|(_, at)| neighbour(at, false).is_none()),
        _ => false,
    }
}

/// Enter, Left, Right or the key that puts back, on one of the page's own rows. False: the row is another page's as well, and does there what it does here.
pub(super) fn acts(s: &mut State, item: Item, act: u32) -> bool {
    match item {
        Item::Screen | Item::AllSettings | Item::ToFront => {
            if act & CONFIRM != 0 {
                goes(s, item);
            }
            return true;
        }
        Item::Sharp | Item::Way | Item::Rays => {}
        _ => return false,
    }
    let Some(real) = real(s, item) else { return true };
    if let Some(why) = not_ready(s, real) {
        s.menu.note = Some(why.to_owned());
        return true;
    }
    if let Some(why) = held(s, item) {
        s.menu.note = Some(why);
        return true;
    }
    if act & RESET != 0 {
        note_recent(real);
        reset(s, real);
        return true;
    }
    match (item, real) {
        (Item::Rays, Item::Start(i)) => {
            note_recent(real);
            let to = usize::from(!rays_are_on(s, i));
            set(s, item, to);
        }
        // (Its list has a line on each of them.)
        _ if act & CONFIRM != 0 => s.menu.look.choosing = values(s, item).map(|(_, at)| at),
        (Item::Sharp, _) => match values(s, item) {
            Some((_, at)) => match neighbour(at, act & LEFT != 0) {
                Some(to) => {
                    note_recent(real);
                    set(s, item, to);
                }
                None => s.menu.look.choosing = Some(at),
            },
            None => {}
        },
        // ("Change" is a button: Left and Right do nothing on it.)
        _ => {}
    }
    true
}

fn goes(s: &mut State, item: Item) {
    let place = &mut s.menu.look;
    place.top = None;
    match item {
        Item::Screen => {
            place.screen = true;
            place.row[0] = 0;
        }
        Item::ToFront => leaves_the_screen(s),
        _ => place.tab = BEHIND,
    }
}

/// From the page of the screen back to the first one, on the row that led there.
pub(super) fn leaves_the_screen(s: &mut State) {
    s.menu.look.screen = false;
    s.menu.look.top = None;
    let at = rows(&tab(s)).iter().position(|item| *item == Item::Screen).unwrap_or(0);
    if let Some(row) = s.menu.look.row.first_mut() {
        *row = at;
    }
}

/// The line of one of the page's own rows.
pub(super) fn line(s: &State, item: Item) -> Line {
    let button = |value: String| Line::Row { label: label(s, item), values: vec![value.clone()], value, control: Control::Choice, dim: false, pending: false };
    match (item, real(s, item)) {
        (Item::Rays, Some(Item::Start(i))) => {
            let on = rays_are_on(s, i);
            let words = ["menu.choice.off", "menu.choice.on"].map(|key| t(key).to_owned());
            let (value, dim) = (words[usize::from(on)].clone(), held(s, item).is_some());
            Line::Row { label: label(s, item), value, values: words.to_vec(), control: Control::Switch(on), dim, pending: extra::waits(s, i) }
        }
        (Item::Sharp, _) => {
            let (all, at) = choices(s, item).unwrap_or_default();
            let values: Vec<String> = all.into_iter().map(|choice| choice.name).collect();
            let value = values.get(at).cloned().unwrap_or_default();
            Line::Row { label: label(s, item), value, values, control: Control::Choice, dim: held(s, item).is_some(), pending: false }
        }
        (Item::Way, _) => button(t("look.front.way.change").to_owned()),
        (Item::Screen, _) => button(screen_in_short(s)),
        (Item::ToFront, _) => button(t("look.list.back").to_owned()),
        _ => button(t("look.tune.value").to_owned()),
    }
}

/// "2560 × 1440 · HDR off · 60 fps".
fn screen_in_short(s: &State) -> String {
    let (w, h) = output_size(s);
    let mut parts = vec![format!("{w} × {h}")];
    if let Some(i) = extra::start("hdr") {
        let on = extra::STARTS[i].values[extra::shown(s, i)].0 == "1";
        parts.push(format!("HDR {}", t(if on { "menu.choice.on" } else { "menu.choice.off" })));
    }
    if let Some(opt) = opt_of(s, "frame_rate") {
        match value_of(opt).or_else(|| opt.by_screen().map(f64::from)) {
            // (1000 is the setting's word for no limit.)
            Some(most) if most >= 1000.0 => parts.push(t("look.front.screen.no_limit").to_owned()),
            Some(most) if most > 0.0 => parts.push(format!("{most:.0} fps")),
            _ => {}
        }
    }
    parts.join(" · ")
}

/// The frame limit where nobody chose one: by the screen, or the game's own, with its number where that is known.
fn limit_of_nobody(opt: &crate::panels::f1::Opt) -> String {
    if opt.classic.is_some() || opt.by_screen().is_some() {
        return opt.display_text(None);
    }
    let game = t("look.front.limit.game").to_owned();
    match opt.title.filter(|most| *most > 0.0 && *most < 1000.0) {
        Some(most) => format!("{game} ({most:.0} fps)"),
        None => game,
    }
}

/// What the help says of another page's row here, where that page speaks of the engine's insides.
pub(super) fn about(s: &State, item: Item) -> Option<String> {
    matches!(item, Item::Opt(_)).then(|| text(word(s, item)?, "about").map(str::to_owned)).flatten()
}

fn sixty_is_on(s: &State) -> bool {
    extra::start("fps60").is_some_and(|i| extra::STARTS[i].values[extra::shown(s, i)].0 == "1")
}

/// The sign before the row.
pub(super) fn icon(s: &State, item: Item) -> MenuIcon {
    match word(s, item).unwrap_or_default() {
        "tune" | "limit" => MenuIcon::Gauge,
        "sixty" | "extra" => MenuIcon::FpsBadge,
        "sharp" | "way" => MenuIcon::Spark,
        "rays" | "hdr" => MenuIcon::Sun,
        "motion" => MenuIcon::Layers,
        "reaction" => MenuIcon::Bolt,
        "screen" => MenuIcon::Monitor,
        "size" => MenuIcon::Fullscreen,
        "all" => MenuIcon::KeyList,
        "back" => MenuIcon::Reset,
        _ => MenuIcon::StarGear,
    }
}

/// Gives the lines of the page their names here, and says what stands beside and under each.
pub(super) fn dress(s: &State, lines: &mut [Line], items: &[(usize, Item)]) -> Vec<dmenu::Front> {
    let mut all = vec![dmenu::Front::default(); lines.len()];
    for &(at, item) in items {
        let Some(word) = word(s, item) else { continue };
        if let Some(Line::Row { label: name, value, .. }) = lines.get_mut(at) {
            *name = label(s, item);
            // (Where nobody chose: what it comes to, and not "Game Default".)
            if let Item::Opt(o) = item
                && s.opts[o].wanted.is_none()
                && s.opts[o].env.is_none()
            {
                match word {
                    "size" => {
                        let (w, h) = output_size(s);
                        *value = format!("{w} × {h}");
                    }
                    "limit" => *value = limit_of_nobody(&s.opts[o]),
                    _ => {}
                }
            }
        }
        let of = |what: &str| text(word, what).unwrap_or_default().to_owned();
        // (What it costs is not said twice: the mark says it while the row is on.)
        let says = match item {
            Item::Rays if !crate::render::card_traces() => of("none"),
            Item::Rays if cost(s, item).is_none() => of("says_cost"),
            _ => of("says"),
        };
        let under = match word {
            "way" => true,
            // (It is on by itself: with "60 fps" off it has a row of its own in the same place.)
            "extra" => sixty_is_on(s),
            _ => false,
        };
        all[at] = dmenu::Front { tech: of("tech"), says, under };
    }
    all
}

/// What the row costs as it is now, where that was measured ([`SOME`]).
pub(super) fn cost(s: &State, item: Item) -> Option<String> {
    let has = match (item, real(s, item)?) {
        (Item::Sharp, Item::Opt(o)) => !unused(s, &s.opts[o]) && percent(s, o) == SHARP[0].0,
        (Item::Rays, Item::Start(i)) => rays_are_on(s, i),
        _ => false,
    };
    has.then(|| t(SOME).to_owned())
}

/// The list "Change" and "Sharper or faster" open: a line on each choice, and which is marked as the best one.
pub(super) fn explained(s: &State, item: Item) -> (Vec<String>, Option<(usize, String)>) {
    let Some((all, _)) = choices(s, item) else { return Default::default() };
    let best = (item == Item::Way && all.len() > 1 && crate::render::upscaler::dlss_is_kept_away().is_none()).then(|| (0, t("look.front.best").to_owned()));
    (all.into_iter().map(|choice| choice.says).collect(), best)
}

/// What is said of one of the page's own rows below the list: its name, its text, its values and its notes. (Ray tracing's is the other page's.)
pub(super) fn help(s: &State, item: Item) -> (String, String, Vec<(String, bool)>, Vec<String>) {
    let (all, at) = choices(s, item).unwrap_or_default();
    let about = || word(s, item).and_then(|word| text(word, "about").or_else(|| text(word, "says"))).unwrap_or_default().to_owned();
    // (While one is chosen from the list: the line of the one the cursor is on.)
    let says = s.menu.look.choosing.and_then(|k| all.get(k)).map_or_else(about, |choice| choice.says.clone());
    let mut notes = Vec::new();
    if let (Item::Sharp, Some(Item::Opt(o))) = (item, real(s, item)) {
        let ((w, h), [a, b]) = (output_size(s), scale_size(s, render_scale::shown_part(s, o)));
        notes.push(i18n::format("look.scale.size", &[&a, &b, &w, &h]));
        notes.extend(s.opts[o].def.env.and_then(|variable| sixty_own::note(s, variable)));
    }
    if item == Item::Way {
        notes.extend(Some(crate::render::upscaler::status()).filter(|says| !says.is_empty()));
    }
    notes.extend(held(s, item));
    let options = all.into_iter().enumerate().map(|(k, choice)| (choice.name, k == at)).collect();
    (label(s, item), says, options, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cards_name_is_short() {
        let names = ["NVIDIA GeForce RTX 4070", "AMD Radeon RX 7800 XT", "Intel(R) Arc(TM) A770 Graphics", "NVIDIA GeForce RTX 4060 Laptop GPU", "AMD Radeon(TM) Graphics"];
        assert_eq!(names.map(short), ["RTX 4070", "RX 7800 XT", "Arc A770", "RTX 4060 Laptop", "AMD Radeon(TM) Graphics"]);
    }

    #[test]
    fn a_step_goes_round_the_three_and_never_from_the_players_own() {
        assert_eq!([0, 1, 2, 3].map(|at| neighbour(at, false)), [Some(1), Some(2), Some(0), None]);
        assert_eq!([0, 1, 2, 3].map(|at| neighbour(at, true)), [Some(2), Some(0), Some(1), None]);
    }

    /// Every text of the page is there in every language, with the same places for numbers and names.
    #[test]
    fn the_page_speaks_every_language() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales");
        let texts = |name: &str| -> std::collections::BTreeMap<String, usize> {
            let file = std::fs::read_to_string(folder.join(name)).unwrap();
            let ours = file.lines().map(str::trim).filter(|line| ["\"look.front.", "\"look.tab.front\"", "\"look.menu_opens.", "\"look.start.menu_opens."].iter().any(|of| line.starts_with(of)));
            let pairs = ours.filter_map(|line| line.split_once("\": \""));
            pairs.map(|(key, says)| (key.to_owned(), says.matches('{').count())).collect()
        };
        let english = texts("en.json");
        assert!(english.len() > 50, "{}", english.len());
        let mut languages = 0;
        for entry in std::fs::read_dir(&folder).unwrap().flatten() {
            let name = entry.file_name().into_string().unwrap();
            if name.ends_with(".json") {
                assert_eq!(texts(&name), english, "{name}");
                languages += 1;
            }
        }
        assert_eq!(languages, 12);
    }
}
