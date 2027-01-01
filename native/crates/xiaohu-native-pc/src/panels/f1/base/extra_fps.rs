//! The choice "Extra fps" (the row `extra_fps`, `XIAOHU_NATIVE_EXTRA_FPS=1` or `2`; off by itself): more drawn frames for a picture that is a little
//! plainer. Two steps: "Faster", a little softer where things move, and "Fastest", softer as a whole and with less of what is small and far.
//!
//! [`PARTS`] is all there is to it, a line for each part. **A part that measures badly is struck by deleting its line**: the row then neither asks for it nor
//! says what one may see of it. Every part has a switch of its own, off by itself, which goes first whatever it says.
//!
//! **Who goes first** stands in [`super::who`]: each part names what is the player's beside it ([`Own`]), and stays away where he has chosen that. "60 fps"
//! says how large the picture is, which model makes it and whether there are rays; nothing here says any of that, but for the lighter model, which counts
//! only where nobody has said one. Both can be on, and where they ask for the same thing (the model, the far things) the one that gives more frames counts:
//! [`beside_sixty`]. The menu shows the one row in two places then, in its own and under "60 fps" (`look.rs`).
//!
//! **On by itself** since 4.3.1, with "Fastest", where nobody chose ([`BY_ITSELF`], the one line that takes it back): the owner held pictures of both against
//! each other on 1 January 2027 and saw no difference. Not where the player has a preset for the best picture or more detail far away, and only with the
//! parts that have run on such a card or are settings of the title's own ([`By`]). An Off of the player's stays, as either step does.
//!
//! Nothing of it is written into the player's other rows, as with "60 fps": off, and all is as it was. It counts from the next start on.
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use xiaohu_native_core::i18n;

use super::begin::MODEL;
use super::sixty::{BOTH_SETS, FAR};
use super::who::{Voice, first};

pub(crate) const SWITCH: &str = "XIAOHU_NATIVE_EXTRA_FPS";
pub(crate) const ROW: &str = "extra_fps";

/// Whether "Fastest" is on where nobody chose. **`false` takes it back: then it is off until somebody chooses it**, in the row, its text and the note too.
pub(super) const BY_ITSELF: bool = true;
/// The step it has then, as the row's value.
pub(super) const ITS_STEP: &str = "2";
/// The line of the menu's own file that says the player has been told.
const TOLD: &str = "extra_fps_told";

/// The cards on which a part is on where nobody chose. (Who chooses a step gets all of it, but for what is NVIDIA's.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    /// On none: something about it is still to be looked at.
    Nobody,
    /// An RTX 20, 30 or 40. (It ran on an RTX 4070 alone; those before it are of the same kind for what the part does.)
    Older,
    /// Every card of NVIDIA's.
    Nvidias,
    /// Every card: a setting of the title's own.
    All,
}

/// The card, as far as [`By`] goes by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Make {
    Older,
    Nvidia,
    Other,
}

fn make_of(card: &str) -> Make {
    if !["NVIDIA", "GeForce"].iter().any(|word| card.contains(word)) {
        Make::Other
    } else if crate::render::older_rtx(card).is_some() || (crate::render::is_rtx_40_or_50(card) && !is_rtx_50(card)) {
        Make::Older
    } else {
        Make::Nvidia
    }
}

/// An RTX 50, or one for work of the same kind: whatever is not known to be an RTX 40.
fn is_rtx_50(card: &str) -> bool {
    !super::rig::rtx_model(card).is_some_and(|model| (4050..=4099).contains(&model))
}

/// What the player may have set himself that a part would change. Then the part stays away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Own {
    /// A line of the menu's own file, whatever it says (one carried over from Classic too).
    Row(&'static str),
    /// Such a line that says "on".
    RowOn(&'static str),
    /// An option of `crate::settings`, chosen by whatever way, or left to the engine with `own`.
    Setting(&'static str),
    /// A variable from outside.
    Said(&'static str),
}
use Own::{Row, RowOn, Said, Setting};

struct Part {
    /// Its word in the log, and in the text that says what one may see: `look.extra_fps.<word>`.
    word: &'static str,
    /// Whether one may see it.
    seen: bool,
    /// Its variables, with what each gets with "Faster" and with "Fastest". Empty: nothing in that step.
    says: &'static [(&'static str, [&'static str; 2])],
    yields: &'static [Own],
    /// For NVIDIA's cards alone: nobody has run it on another.
    nvidia: bool,
    /// Where it is on though nobody chose.
    by: By,
}

/// The parts, a line each, those first that give the most for what one sees. What each is worth stands in `docs/PC_RENDER.md` beside the switch, once it is
/// measured. "Faster" has only what is known to win: the lighter model gives nearly all of it. What nobody has measured or looked at yet is in "Fastest" alone.
/// Not by itself: `level`. What lights the hits of rays takes glass for solid where its texture is read too coarsely (`render/samplers.rs`), and nobody has
/// looked at a room behind a window with it. Nor `lamps`: where many lamps meet at night what moves
/// loses its shadow, and nobody has measured what that gives. `sun` and `slant` never ran on an RTX 50, a Radeon or an Intel card.
///
/// Never `XIAOHU_NATIVE_PC_SKY_REST`, which was here until 1 January 2027: it leaves out the sky's work by the number of the frame alone, and the title does some
/// of that work in some frames only. What falls into a frame at rest is never done, and the sky stayed as by day after the clock had gone from 13:00 to 23:00.
#[rustfmt::skip]
const PARTS: &[Part] = &[
    Part { word: "model", seen: true, says: &[("XIAOHU_NATIVE_DLSS_LIGHTER", ["1", "1"])], yields: &[Setting("dlss_preset")], nvidia: true, by: By::Nvidias },
    Part { word: "sun", seen: true, says: &[("XIAOHU_NATIVE_PC_CASCADE_REST", ["1", "1"]), ("XIAOHU_NATIVE_PC_CASCADE_REST_FAST", ["", "1"])], yields: &[RowOn("crisp_shadows"), Said("XIAOHU_NATIVE_CRISP_SHADOWS")], nvidia: false, by: By::Older },
    Part { word: "level", seen: true, says: &[("XIAOHU_NATIVE_CALM_MIP", ["", "1"]), ("XIAOHU_NATIVE_CALM_MIP_BY", ["", "0.585"])], yields: &[Setting("mip_bias"), Setting("texture_level_bias")], nvidia: false, by: By::Nobody },
    Part { word: "further", seen: true, says: &[("XIAOHU_NATIVE_OPTIMISED_FURTHER", ["", "1"])], yields: &[Row("optimised"), Said("XIAOHU_NATIVE_OPTIMISED")], nvidia: false, by: By::All },
    Part { word: "slant", seen: true, says: &[("XIAOHU_NATIVE_ANISO_CAP", ["", "1"]), ("XIAOHU_NATIVE_ANISO_CAP_MAX", ["", "4"])], yields: &[Row("aniso"), Said("XIAOHU_NATIVE_ANISO")], nvidia: false, by: By::Older },
    Part { word: "lamps", seen: true, says: &[("XIAOHU_NATIVE_PC_FEWER_LAMP_MAPS", ["", "1"])], yields: &[Setting("local_shadow_quality")], nvidia: false, by: By::Nobody },
];

impl Part {
    /// Whether step `step` (1 or 2) has it.
    fn is_in(&self, step: usize) -> bool {
        self.given(step).next().is_some()
    }

    /// Whether a card of this make has it where nobody chose.
    fn is_by_itself(&self, make: Make) -> bool {
        match self.by {
            By::Nobody => false,
            By::Older => make == Make::Older,
            By::Nvidias => make != Make::Other,
            By::All => true,
        }
    }

    fn given(&self, step: usize) -> impl Iterator<Item = (&'static str, &'static str)> + use<> {
        self.says.iter().filter_map(move |(variable, values)| Some((*variable, *values.get(step.checked_sub(1)?)?))).filter(|(_, value)| !value.is_empty())
    }
}

/// The step a value means: 0 (off), 1 or 2.
fn step_of(said: &str) -> usize {
    match said.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" | "faster" => 1,
        "2" | "fastest" => 2,
        _ => 0,
    }
}

/// The step as a value of the row, for a variable's.
pub(in crate::panels::f1) fn token(said: &str) -> &'static str {
    ["0", "1", "2"][step_of(said)]
}

/// The step that counts: the variable goes before the menu's file.
fn wanted(outside: Option<&str>, kept: Option<&str>) -> usize {
    outside.filter(|said| !said.trim().is_empty()).or(kept).map_or(0, step_of)
}

/// The step this start has, 0 (off), 1 or 2, and whether that is so because nobody chose.
fn asked(settings: &Path) -> (usize, bool) {
    let (outside, kept) = (std::env::var(SWITCH).ok().filter(|said| !said.trim().is_empty()), super::super::menu_value(settings, ROW));
    asked_of(outside.as_deref(), kept.as_deref(), super::begin::extra_by_itself())
}

fn asked_of(outside: Option<&str>, kept: Option<&str>, by_itself: bool) -> (usize, bool) {
    let itself = outside.is_none() && kept.is_none() && by_itself;
    (if itself { step_of(ITS_STEP) } else { wanted(outside, kept) }, itself)
}

/// The step this start has: 0 (off), 1 or 2.
pub(super) fn step(settings: &Path) -> usize {
    asked(settings).0
}

/// The card this run began with, and whether it has the step because nobody chose: for the words of the menu and for the note.
static MAKE: OnceLock<(Make, bool)> = OnceLock::new();

/// What the player is told once, at the first start that has it on by itself: over which head, and the words. Writes that down. Once the menu is loaded.
pub(crate) fn tells_once() -> Option<(String, String)> {
    if runs() == 0 || !MAKE.get().is_some_and(|(_, itself)| *itself) {
        return None;
    }
    let mut guard = super::super::state();
    let s = guard.as_mut()?;
    if super::super::menu::values(s).contains_key(TOLD) {
        return None;
    }
    super::super::menu::set_value(s, TOLD, Some("1"));
    Some((i18n::text("look.start.extra_fps.label").to_owned(), i18n::text("look.extra_fps.is_on").to_owned()))
}

/// The step this run began with, for the words of "60 fps".
static RUNS: AtomicUsize = AtomicUsize::new(0);

/// See [`RUNS`].
pub(super) fn runs() -> usize {
    RUNS.load(Relaxed)
}

/// What "60 fps" says of `variable` with this step beside it, in the place of its own `value`. Both ask for a lighter model and for simpler far things: the one
/// that gives more frames counts, not the one that stands first, and never the two added up.
/// - The model: the word `faster` is one lighter than the card's own, and never more than the K of "60 fps" (`render/dlss.rs`); E is the lightest there is.
/// - The far things: both sets together, of which the step further (`XIAOHU_NATIVE_OPTIMISED_FURTHER`) takes the lesser distance and not a part of a part.
pub(super) fn beside_sixty(step: usize, variable: &str, value: &'static str) -> &'static str {
    let asks = |word: &str| PARTS.iter().any(|part| part.word == word && part.is_in(step));
    match variable {
        MODEL if value != "e" && asks("model") => "faster",
        FAR if asks("further") => BOTH_SETS,
        _ => value,
    }
}

/// The name of a step, as the row has it.
pub(super) fn name(step: usize) -> &'static str {
    i18n::text(["menu.choice.off", "menu.choice.extra_faster", "menu.choice.extra_fastest"][step.min(2)])
}

/// What a start has of it.
#[derive(Debug, Default, PartialEq)]
struct Plan {
    gives: Vec<(&'static str, &'static str)>,
    /// The parts that stay away because something in their place is the player's.
    his: Vec<&'static str>,
}

/// A step somebody chose.
#[cfg(test)]
fn plan(step: usize, nvidia: bool, is_his: impl Fn(Own) -> bool) -> Plan {
    plan_of(step, nvidia, None, is_his)
}

/// `itself`: nobody chose, and the card is of this make. `is_his`: whether the player set that himself.
fn plan_of(step: usize, nvidia: bool, itself: Option<Make>, is_his: impl Fn(Own) -> bool) -> Plan {
    let mut plan = Plan::default();
    for part in PARTS.iter().filter(|part| part.is_in(step) && (nvidia || !part.nvidia) && itself.is_none_or(|make| part.is_by_itself(make))) {
        let his = |outside: bool| part.yields.iter().any(|&own| matches!(own, Said(_)) == outside && is_his(own));
        let speaks = |voice| match voice {
            Voice::Outside => his(true),
            Voice::Files => his(false),
            Voice::Extra => true,
            _ => false,
        };
        match first(speaks) {
            Voice::Extra => plan.gives.extend(part.given(step)),
            _ => plan.his.push(part.word),
        }
    }
    plan
}

/// Before the settings are read, and behind "60 fps": the variables this start gets. (`give` of `begin.rs` leaves what somebody said outside.)
pub(super) fn at_the_start(settings: &Path) -> Vec<(&'static str, &'static str)> {
    let kept = |row: &str| super::super::menu_value(settings, row);
    let outside = |variable: &str| std::env::var_os(variable).is_some_and(|said| !said.is_empty()) && !super::super::by_menu(variable);
    let (step, itself) = asked(settings);
    RUNS.store(step, Relaxed);
    if step == 0 {
        return Vec::new();
    }
    let options: Vec<&'static str> = PARTS.iter().flat_map(|part| part.yields).filter_map(|own| if let Setting(key) = own { Some(*key) } else { None }).collect();
    let chosen = crate::settings::chosen_of(settings, &options);
    let card = crate::settings::before_load(settings, |_| false).card.unwrap_or_default();
    let make = make_of(&card);
    let nvidia = make != Make::Other;
    let _ = MAKE.set((make, itself));
    // (What "60 fps" holds in this start is what "60 fps" says, whatever the player's files have: see `beside_sixty`.)
    let held = |row: &str| super::sixty_own::variable_of(row).is_some_and(super::begin::of_sixty);
    let plan = plan_of(step, nvidia, itself.then_some(make), |own| match own {
        Row(row) => kept(row).is_some() && !held(row),
        RowOn(row) => kept(row).is_some_and(|value| value.trim() == "1"),
        Setting(key) => chosen.contains(&key) && !held(key),
        Said(variable) => outside(variable),
    });
    tracing::info!("menu: \"Extra fps\", step {step} of 2 ({SWITCH}=0: off): {} switches; left as the player has it: {:?}; {}", plan.gives.len(), plan.his, if itself { "on by itself, nobody chose" } else { "chosen" });
    plan.gives
}

/// What one may see of it with the value at place `step` of the row; `itself`: nobody chose it, so only the parts count that are on then. None: it is off.
pub(in crate::panels::f1) fn note(step: usize, itself: bool) -> Option<String> {
    let make = MAKE.get().map_or(Make::Older, |(make, _)| *make);
    let seen: Vec<&str> = PARTS.iter().filter(|part| part.seen && part.is_in(step) && (!itself || part.is_by_itself(make))).map(|part| i18n::text(text_of(part.word))).collect();
    (!seen.is_empty()).then(|| i18n::format("look.extra_fps.sees", &[&seen.join("; ")]))
}

fn text_of(word: &str) -> &'static str {
    match word {
        "slant" => "look.extra_fps.slant",
        "sun" => "look.extra_fps.sun",
        "lamps" => "look.extra_fps.lamps",
        "level" => "look.extra_fps.level",
        "further" => "look.extra_fps.further",
        "model" => "look.extra_fps.model",
        _ => "?",
    }
}

/// Every variable it says.
#[cfg(test)]
pub(super) fn variables() -> Vec<&'static str> {
    PARTS.iter().flat_map(|part| part.says).map(|(variable, _)| *variable).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOBODY: fn(Own) -> bool = |_| false;

    #[test]
    fn a_variable_goes_before_the_menu_and_off_is_nothing() {
        assert_eq!([None, Some(""), Some("0"), Some("off"), Some("3"), Some("1"), Some(" On "), Some("2"), Some("Fastest")].map(|kept| wanted(None, kept)), [0, 0, 0, 0, 0, 1, 1, 2, 2]);
        assert_eq!([wanted(Some("0"), Some("2")), wanted(Some("2"), Some("0")), wanted(Some(" "), Some("1"))], [0, 2, 1]);
        assert_eq!(["", "0", "1", "on", "2", "fastest"].map(token), ["0", "0", "1", "1", "2", "2"]);
        assert_eq!(plan(0, true, NOBODY), Plan::default());
        assert!(note(0, false).is_none() && note(3, false).is_none());
    }

    /// What the player set himself wins, part by part, and takes nothing else with it.
    #[test]
    fn what_the_player_set_himself_wins() {
        for step in [1, 2] {
            let all = plan(step, true, NOBODY);
            assert!(all.his.is_empty());
            for part in PARTS.iter().filter(|part| part.is_in(step)) {
                for &own in part.yields {
                    let with = plan(step, true, |asked| asked == own);
                    assert!(with.his.contains(&part.word), "{}: {own:?}", part.word);
                    assert!(part.given(step).all(|given| !with.gives.contains(&given)), "{}: {own:?}", part.word);
                    // All that is not his is there still.
                    let others = PARTS.iter().filter(|other| other.is_in(step) && !other.yields.contains(&own)).flat_map(|other| other.given(step));
                    assert_eq!(others.collect::<Vec<_>>(), with.gives, "{own:?}");
                }
            }
        }
    }

    /// "60 fps" says the size, the model, the rays and the set of far things, and nothing here says one of those: it cannot be talked out of them.
    #[test]
    fn nothing_here_says_what_sixty_says() {
        let given: Vec<_> = [1, 2].into_iter().flat_map(|step| plan(step, true, NOBODY).gives).collect();
        for variable in super::super::begin::SIXTY.iter().map(|(variable, _)| *variable).chain([super::super::sixty::RAYS, super::super::begin::RECONSTRUCTION, "XIAOHU_NATIVE_FSR_VERSION"]) {
            assert!(given.iter().all(|(of, _)| *of != variable), "{variable}");
        }
    }

    /// Nobody chose: "Fastest" by the one constant, and whatever somebody chose, an Off too, goes before it.
    #[test]
    fn nobody_chose_is_fastest_and_every_choice_stays() {
        assert_eq!([asked_of(None, None, true), asked_of(None, None, false)], [(2, true), (0, false)]);
        for (word, step) in [("0", 0), ("off", 0), ("1", 1), ("2", 2)] {
            assert_eq!([asked_of(None, Some(word), true), asked_of(Some(word), None, true)], [(step, false); 2], "{word}");
        }
        assert_eq!(asked_of(Some("0"), Some("2"), true), (0, false));
        assert_eq!(ITS_STEP, super::super::begin::value_by_itself(ROW));
        for key in ["look.extra_fps.is_on", "look.extra_fps.default", "look.start.extra_fps_here.about"] {
            assert!(i18n::lookup(key).is_some(), "{key}");
        }
    }

    /// Where nobody chose, a card has only what ran on its like or is the title's own, and never what may make windows solid to rays.
    #[test]
    fn by_itself_it_has_only_what_ran_on_such_a_card() {
        let cards = ["NVIDIA GeForce RTX 4070", "NVIDIA GeForce RTX 3080", "NVIDIA GeForce RTX 2060", "NVIDIA GeForce RTX 5070", "NVIDIA GeForce GTX 1660 Ti", "AMD Radeon RX 9070 XT", "Intel(R) Arc(TM) B580 Graphics", ""];
        assert_eq!(cards.map(make_of), [Make::Older, Make::Older, Make::Older, Make::Nvidia, Make::Nvidia, Make::Other, Make::Other, Make::Other]);
        let words = |make: Make| PARTS.iter().filter(|part| part.is_in(2) && part.is_by_itself(make)).map(|part| part.word).collect::<Vec<_>>();
        assert_eq!(words(Make::Older), ["model", "sun", "further", "slant"]);
        assert_eq!(words(Make::Nvidia), ["model", "further"]);
        assert_eq!(words(Make::Other), ["further"]);
        for make in [Make::Older, Make::Nvidia, Make::Other] {
            let gives = plan_of(2, make != Make::Other, Some(make), NOBODY).gives;
            assert!(gives.iter().all(|(variable, _)| !variable.contains("CALM_MIP") && !variable.contains("FEWER_LAMP_MAPS")), "{make:?}");
            // The player's own rows win here as well: what is left gives way to none.
            let left = plan_of(2, make != Make::Other, Some(make), |_| true).gives;
            assert!(left.iter().all(|given| PARTS.iter().any(|part| part.yields.is_empty() && part.given(2).any(|other| other == *given))), "{make:?}");
        }
        for given in [("XIAOHU_NATIVE_CALM_MIP", "1"), ("XIAOHU_NATIVE_PC_FEWER_LAMP_MAPS", "1")] {
            assert!(plan(2, true, NOBODY).gives.contains(&given), "who chooses it has all of it: {given:?}");
        }
    }

    /// Where both are on and ask for the same thing, the one that gives more frames counts, whichever stands first, and nothing is said twice.
    #[test]
    fn beside_sixty_the_one_with_more_frames_counts() {
        use super::super::begin::{SCALE, SIXTY_SET};
        for step in [0, 1, 2] {
            assert_eq!(beside_sixty(step, MODEL, "k"), if step > 0 { "faster" } else { "k" }, "{step}");
            assert_eq!(beside_sixty(step, MODEL, "e"), "e", "{step}: the lightest there is");
            assert_eq!(beside_sixty(step, FAR, SIXTY_SET), if step == 2 { BOTH_SETS } else { SIXTY_SET }, "{step}");
            assert_eq!(beside_sixty(step, SCALE, "balanced"), "balanced", "{step}: nobody else says it");
            assert!(plan(step, true, NOBODY).gives.iter().all(|(variable, _)| ![MODEL, FAR].contains(variable)), "{step}");
        }
        // The menu finds the variable "60 fps" holds of each row a part gives way to, where it holds one.
        assert_eq!(["dlss_preset", "optimised", "aniso"].map(super::super::sixty_own::variable_of), [Some(MODEL), Some(FAR), None]);
        assert_eq!([0, 1, 2, 3].map(name), [name(0), name(1), name(2), name(2)]);
    }

    /// "Fastest" has all that "Faster" has, or more of it; no variable is said by two parts; what was run on NVIDIA's cards alone goes to no other.
    #[test]
    fn each_step_goes_on_from_the_one_before() {
        assert!(PARTS.iter().all(|part| part.is_in(2)), "none goes away with the second step");
        for (i, a) in PARTS.iter().enumerate() {
            assert!(PARTS.iter().skip(i + 1).all(|b| a.word != b.word && a.says.iter().all(|(of, _)| b.says.iter().all(|(other, _)| of != other))), "{}", a.word);
        }
        let others = plan(2, false, NOBODY).gives;
        assert!(PARTS.iter().filter(|part| part.nvidia).flat_map(|part| part.given(2)).all(|given| !others.contains(&given)));
    }

    /// "Faster" is the lighter model and the sun's far maps, nothing nobody has measured; on a card that is not NVIDIA's the maps are left.
    #[test]
    fn faster_has_only_what_is_known_to_win() {
        let (model, maps) = (("XIAOHU_NATIVE_DLSS_LIGHTER", "1"), ("XIAOHU_NATIVE_PC_CASCADE_REST", "1"));
        assert_eq!(plan(1, true, NOBODY).gives, vec![model, maps]);
        assert_eq!(plan(1, false, NOBODY).gives, vec![maps]);
    }

    /// Work the title does in some frames only must not be left out by the number of the frame: no step and no card has these.
    #[test]
    fn nothing_rests_by_the_number_of_the_frame_alone() {
        for variable in ["XIAOHU_NATIVE_PC_SKY_REST", "XIAOHU_NATIVE_PC_POST_REST"] {
            assert!(!variables().contains(&variable), "{variable}");
        }
    }

    /// Every row and option a part gives way to is there, and every part one may see has its words.
    #[test]
    fn the_rows_are_there_and_what_is_seen_has_words() {
        for part in PARTS {
            for own in part.yields {
                match own {
                    Row(row) | RowOn(row) => assert!(super::super::super::extra::start(row).is_some(), "{row}"),
                    Setting(key) => assert!(xiaohu_native_game::settings::SETTINGS.iter().any(|def| def.key == *key), "{key}"),
                    Said(variable) => assert!(variable.starts_with("XIAOHU_NATIVE_")),
                }
            }
            assert_eq!(i18n::lookup(text_of(part.word)).is_some(), part.seen, "{}", part.word);
        }
        let row = &super::super::super::extra::STARTS[super::super::super::extra::start(ROW).unwrap()];
        assert_eq!((row.first, row.values.iter().map(|value| value.0).collect::<Vec<_>>()), (Some(SWITCH), vec!["0", "1", "2"]));
    }
}
