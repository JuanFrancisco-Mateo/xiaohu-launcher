//! "Tune my PC" tried on paper. A real run takes four minutes and there is one PC to run it on; here the search plays against forty PCs that are only
//! arithmetic, many times each, and what comes of it is counted. Tests only: nothing of it is in the player's program.
//!
//! The search is the real one: its own steps are walked ([`play`]), and its rounds get frames from a model ([`Pc`], [`Street`]) in the place of the
//! game's. The model knows what the search can only guess: how many frames a second a set gives without the street's waves, and whether a better
//! looking one would have done. Its numbers come from real logs where there are some, and are reckoned from them where not; each says which. So a
//! count here says whether one way of searching is better than another, and not how often a player is served.
//!
//! The same random numbers come each time: a count changes only where the search or the model does. The whole table, with the worst cases:
//! `cargo test -p xiaohu-native-pc tune::paper -- --ignored --nocapture`.
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use super::{BETWEEN, LEVERS, LOW, Limit, Measure, Own, PROBE, Step, Tune};

// ---- The PC ---------------------------------------------------------------------------------------------------------------------------------

/// Milliseconds of the processor for a frame without rays: a fast one, a good one, a middling one, a slow one, an old one. [guessed]
const FAST: f64 = 6.5;
const GOOD: f64 = 8.5;
const MID: f64 = 11.5;
const SLOW: f64 = 15.0;
const OLD: f64 = 20.0;
const HD: (u32, u32) = (1920, 1080);
const QHD: (u32, u32) = (2560, 1440);
const WIDE: (u32, u32) = (3440, 1440);
const UHD: (u32, u32) = (3840, 2160);

/// A PC and what its player has set: a picture of `picture`, drawn at DLSS Quality, with rays or without; people and traffic in full, the view at the
/// 70 hundredths that a start where nobody chose has, textures in full.
#[derive(Clone, Copy)]
struct Pc {
    card: &'static str,
    /// How fast the card is without rays, and at rays; an RTX 4070 is 1. [the makers' and the papers' usual ratios]
    speed: f64,
    ray: f64,
    gb: u32,
    picture: (u32, u32),
    processor: f64,
    rays: bool,
}

const fn pc(card: &'static str, speed: f64, ray: f64, gb: u32, picture: (u32, u32), processor: f64, rays: bool) -> Pc {
    Pc { card, speed, ray, gb, picture, processor, rays }
}

static PCS: [Pc; 40] = [
    pc("RTX 2060", 0.42, 0.30, 6, HD, MID, false),
    pc("RTX 2060", 0.42, 0.30, 6, HD, SLOW, true),
    pc("RTX 2060", 0.42, 0.30, 6, QHD, MID, false),
    pc("RTX 2070 Super", 0.57, 0.42, 8, HD, SLOW, false),
    pc("RTX 2070 Super", 0.57, 0.42, 8, QHD, MID, true),
    pc("RTX 2080 Ti", 0.74, 0.55, 11, QHD, SLOW, true),
    pc("RTX 2080 Ti", 0.74, 0.55, 11, UHD, MID, false),
    pc("RTX 3060", 0.50, 0.42, 12, HD, MID, true),
    pc("RTX 3060", 0.50, 0.42, 12, QHD, MID, false),
    pc("RTX 3060 Ti", 0.68, 0.58, 8, HD, SLOW, true),
    pc("RTX 3060 Ti", 0.68, 0.58, 8, QHD, GOOD, true),
    pc("RTX 3060 Ti", 0.68, 0.58, 8, UHD, MID, false),
    pc("RTX 3070", 0.77, 0.65, 8, HD, OLD, true),
    pc("RTX 3070", 0.77, 0.65, 8, QHD, MID, true),
    pc("RTX 3070", 0.77, 0.65, 8, QHD, MID, false),
    pc("RTX 3080", 0.98, 0.85, 10, QHD, MID, true),
    pc("RTX 3080", 0.98, 0.85, 10, UHD, GOOD, true),
    pc("RTX 3090", 1.08, 0.95, 24, UHD, GOOD, true),
    pc("RTX 4060", 0.58, 0.60, 8, HD, GOOD, true),
    pc("RTX 4060", 0.58, 0.60, 8, HD, OLD, false),
    pc("RTX 4060", 0.58, 0.60, 8, QHD, MID, false),
    pc("RTX 4060 Ti", 0.72, 0.74, 8, QHD, MID, true),
    pc("RTX 4060 Ti", 0.72, 0.74, 16, QHD, GOOD, true),
    pc("RTX 4070", 1.0, 1.0, 12, HD, SLOW, true),
    pc("RTX 4070", 1.0, 1.0, 12, QHD, GOOD, true),
    pc("RTX 4070", 1.0, 1.0, 12, QHD, SLOW, true),
    pc("RTX 4070", 1.0, 1.0, 12, QHD, GOOD, false),
    pc("RTX 4070", 1.0, 1.0, 12, WIDE, GOOD, true),
    pc("RTX 4070", 1.0, 1.0, 12, UHD, GOOD, true),
    pc("RTX 4070 Ti", 1.22, 1.22, 12, UHD, FAST, true),
    pc("RTX 4080", 1.5, 1.5, 16, UHD, FAST, true),
    pc("RTX 4080", 1.5, 1.5, 16, QHD, OLD, true),
    pc("RTX 4090", 1.95, 2.0, 24, UHD, FAST, true),
    pc("RTX 4090", 1.95, 2.0, 24, QHD, MID, true),
    pc("RTX 5060", 0.69, 0.72, 8, HD, MID, true),
    pc("RTX 5060 Ti", 0.82, 0.88, 16, QHD, MID, true),
    pc("RTX 5070", 1.12, 1.15, 12, QHD, SLOW, true),
    pc("RTX 5070 Ti", 1.38, 1.45, 16, UHD, GOOD, true),
    pc("RTX 5080", 1.6, 1.7, 16, UHD, GOOD, false),
    pc("RTX 5090", 2.35, 2.5, 24, UHD, FAST, true),
];

/// What is set: the numbers of the settings the search lowers.
#[derive(Clone, Copy, PartialEq)]
struct At {
    crowd: f64,
    view: f64,
    textures: f64,
    size: f64,
}

/// What nobody has changed.
const OWN: At = At { crowd: 1.0, view: 0.7, textures: 0.0, size: 2.0 / 3.0 };

impl At {
    /// With another value of one setting, by the words the search says ("default": the player's own).
    fn sets(&mut self, key: &str, value: &str) {
        let number = || LEVERS.iter().filter(|lever| lever.keys.contains(&key)).flat_map(|lever| lever.steps).find(|(text, _)| *text == value).map(|(_, number)| *number);
        let number = if value == "default" { None } else { Some(number().unwrap_or_else(|| panic!("{key} = {value}"))) };
        match key {
            "crowd_density" => self.crowd = number.unwrap_or(OWN.crowd),
            "draw_distance" => self.view = number.unwrap_or(OWN.view),
            "texture_detail" => self.textures = number.unwrap_or(OWN.textures),
            "upscaler_mode" => self.size = number.unwrap_or(OWN.size),
            // (It goes with the people.)
            "traffic_density" => {}
            _ => panic!("the paper PC has no {key}"),
        }
    }
}

/// How much the frames of one place differ from each other: with this the slowest hundredth takes 1.48 times as long as the mean. (1.41 to 1.57 in the
/// rounds of `opus-tune-d1`, `-d2`, `-r3` and `-r7`.)
const ROUGH: f64 = 0.18;
/// MiB of textures that the engine keeps for later; all of them go when the size of the picture is changed, and do not come back during a run. (Runs r3,
/// r4 and r7: 8,089, 7,788 and 7,698 MiB before the look at the limit, and 5,613, 5,678 and 5,710 behind it.) They fill a card to nine tenths of what the
/// game may have, and give way there.
const FOR_LATER: f64 = 1900.0;
const FULL: f64 = 0.9;

impl Pc {
    fn named(&self) -> String {
        format!("{} {} GB {}x{}{} processor {}", self.card, self.gb, self.picture.0, self.picture.1, if self.rays { " rays" } else { "" }, self.processor)
    }

    /// The MiB the game may have. (Windows gives it 11,242 of 12,282.)
    fn may_have(&self) -> f64 {
        0.915 * f64::from(self.gb) * 1024.0
    }

    /// Milliseconds of the card and of the processor for a frame, and MiB on the card without what is kept for later.
    /// The card: 16.3 ms on an RTX 4070 at 2560x1440, DLSS Quality, with rays, of which Performance takes off a tenth (`opus-pair430-1-2B-150`; the
    /// looks at the limit gave 4 to 13 hundredths). People and view: reckoned from "Optimised", 2.7 frames a second of 57. `runs`: while the search
    /// looks; coarser textures freed nothing then, in the 15 s they had (`-d2`, `-r3`, `-r7`).
    fn work(&self, at: At, runs: bool) -> (f64, f64, f64) {
        let out = f64::from(self.picture.0) * f64::from(self.picture.1) / 1e6;
        let drawn = out * at.size * at.size;
        let rays = if self.rays { 2.9 / self.ray * (0.6 + 0.4 * drawn / 1.64) } else { 0.0 };
        let card = ((6.5 + 2.4 * drawn + 0.8 * out) / self.speed + rays) * (1.0 - 0.10 * (OWN.view - at.view) - 0.03 * (1.0 - at.crowd));
        let processor = self.processor * if self.rays { 1.15 } else { 1.0 } * (1.0 - 0.16 * (1.0 - at.crowd) - 0.28 * (OWN.view - at.view));
        let coarser = if runs || at.textures < 0.5 { 0.0 } else if at.textures < 1.5 { 700.0 } else { 1100.0 };
        // (Cards of 8 GB and less give a gigabyte back by themselves: `opus-sm-eight0` and `-eight1`.)
        let memory = 4050.0 + if self.rays { 1000.0 } else { 0.0 } + 220.0 * drawn + 300.0 * out - if self.gb <= 8 { 1000.0 } else { 0.0 } - coarser;
        (card, processor, memory)
    }

    /// What memory that is over the limit costs a frame, in milliseconds. (A player's RTX 3060 Ti: 27 to 32 ms in the place of 24 to 26, with 470 MiB
    /// too many.)
    fn over(&self, memory: f64) -> f64 {
        8.0 * (memory - self.may_have()).max(0.0) / 1024.0
    }

    /// What the player gets with these settings when there are no waves: the frames a second, and how long the slowest hundredth takes.
    fn truth(&self, at: At) -> Measure {
        static ROUGHS: OnceLock<[Vec<f64>; 2]> = OnceLock::new();
        let [cards, processors] = ROUGHS.get_or_init(|| {
            let mut dice = Dice(7);
            [1.0f64, 1.15].map(|more| (0..3000).map(|_| (more * ROUGH * dice.normal() - ROUGH * ROUGH / 2.0).exp()).collect())
        });
        let (card, processor, memory) = self.work(at, false);
        let card = card + self.over(memory);
        let times: Vec<f32> = cards.iter().zip(processors).map(|(c, p)| (card * c).max(processor * p) as f32).collect();
        Measure::of(&times).unwrap()
    }

    /// What holds the frames of the player's settings; none: both, near enough.
    fn limit(&self) -> Option<Limit> {
        let (card, processor, memory) = self.work(OWN, false);
        let card = card + self.over(memory);
        match () {
            () if card > 1.12 * processor => Some(Limit::Card),
            () if processor > 1.12 * card => Some(Limit::Processor),
            () => None,
        }
    }

    /// What the player has of a setting, as the search asks for it.
    fn own(&self, key: &str) -> Option<Own> {
        let value = match key {
            "crowd_density" | "traffic_density" => OWN.crowd,
            "draw_distance" => OWN.view,
            "texture_detail" => OWN.textures,
            "upscaler_mode" => OWN.size,
            _ => return None,
        };
        Some(Own { value: Some(value), back: "default".into(), by_hand: false, held: false })
    }
}

// ---- The street -----------------------------------------------------------------------------------------------------------------------------

/// Random numbers that are the same each time (mulberry32).
struct Dice(u32);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let a = self.0;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }

    fn normal(&mut self) -> f64 {
        let far = (-2.0 * (1.0 - self.roll()).ln()).sqrt();
        far * (std::f64::consts::TAU * self.roll()).cos()
    }
}

/// How restless a PC and its street are: the height of the waves that go through a run, as a share of a frame, and how far one start is from another.
#[derive(Clone, Copy)]
struct Restless {
    name: &'static str,
    waves: f64,
    starts: f64,
}

/// As the bench was in the night of 1 Jan 2027, beside other work: two rounds one after the other 1 to 3 hundredths apart, a minute apart up to 15, and
/// 52, 55, 61 and 69 frames a second in four starts with the same settings. The model: 2 (at times 6), 5 (at times 14), and 53 to 70.
const AS_LOGGED: Restless = Restless { name: "as in our logs", waves: 0.065, starts: 0.08 };
/// A PC on which nothing else works. [guessed: less than half of that]
const CALM: Restless = Restless { name: "a calm PC", waves: 0.025, starts: 0.03 };
/// How long a wave is, in seconds.
const SLOWLY: f64 = 27.0;
const WAVES: usize = 24;

/// One start of the game, standing at the benchmark's first place.
struct Street<'a> {
    pc: &'a Pc,
    dice: Dice,
    at: At,
    /// Seconds since the place was reached, and when the size of the picture changed last.
    now: f64,
    sized: f64,
    /// This start against others, and the waves: how fast each is, and where it begins.
    level: f64,
    waves: Vec<(f64, f64)>,
    high: f64,
    for_later: f64,
}

impl<'a> Street<'a> {
    fn new(pc: &'a Pc, restless: Restless, seed: u32) -> Street<'a> {
        let mut dice = Dice(seed);
        let level = (restless.starts * dice.normal()).exp();
        let waves = (0..WAVES).map(|_| (dice.normal() / SLOWLY, std::f64::consts::TAU * dice.roll())).collect();
        let for_later = if pc.gb > 8 { FOR_LATER } else { FOR_LATER / 2.0 };
        Street { pc, dice, at: OWN, now: 0.0, sized: -99.0, level, waves, high: restless.waves * (2.0 / WAVES as f64).sqrt(), for_later }
    }

    fn set(&mut self, key: &str, value: &str) {
        let size = self.at.size;
        self.at.sets(key, value);
        if self.at.size != size {
            (self.sized, self.for_later) = (self.now, 0.0);
        }
    }

    /// How much longer a frame takes at this second than it would without waves: also just after the place is reached, and after a change of size.
    fn slow(&self, at: f64) -> f64 {
        let wave: f64 = self.waves.iter().map(|(fast, begins)| (fast * at + begins).cos()).sum();
        self.level * (self.high * wave).exp() * (1.0 + 0.15 * (-at / 6.0).exp() + 0.08 * (-(at - self.sized) / 3.0).exp())
    }

    /// The frames of one round, the card's memory (had, and may have had, in bytes) and the milliseconds the card worked for a frame by its own clock.
    /// (That clock sees nine tenths of it: 13.0 of 14.5 ms in `opus-tune-r3`, 14.5 of 16.4 in `-r7`.)
    fn round(&mut self, ms: u128) -> (Vec<f32>, [u64; 2], f32) {
        let (card, processor, memory) = self.pc.work(self.at, true);
        let memory = memory.max((memory + self.for_later).min(FULL * self.pc.may_have()));
        let card = card + self.pc.over(memory);
        let (long, mut times, mut at, mut next, mut slow, mut all) = (ms as f64, Vec::new(), 0.0, 0.0, 1.0, 0.0);
        while at < long {
            if at >= next {
                slow = self.slow(self.now + at / 1000.0);
                next += 250.0;
            }
            let one = card * (ROUGH * self.dice.normal() - ROUGH * ROUGH / 2.0).exp();
            let other = processor * (1.15 * ROUGH * self.dice.normal() - ROUGH * ROUGH / 2.0).exp();
            let frame = slow * one.max(other);
            times.push(frame as f32);
            (at, all) = (at + frame, all + slow);
        }
        self.now += long / 1000.0;
        let clock = card * all / times.len() as f64 * (0.90 + 0.02 * self.dice.normal());
        let bytes = |mib: f64| (mib.max(0.0) as u64) << 20;
        (times, [bytes(memory), bytes(self.pc.may_have())], clock as f32)
    }
}

// ---- The search plays -----------------------------------------------------------------------------------------------------------------------

/// A way of searching: how it is made for a PC and a goal, and what it hears of a round besides its frames and its memory (the card's clock).
struct Way {
    name: &'static str,
    made: fn(u32, &Pc) -> Tune,
    hears: fn(&mut Tune, &str, f32),
}

/// With `XIAOHU_NATIVE_TUNE_KNOWS=0`.
const AS_IT_IS: Way = Way { name: "as it was", made: |goal, pc| Tune::new(goal, false, |key| pc.own(key)), hears: |_, _, _| {} };

/// Without the further ways to the goal (`Tune::jump`, `goes_on`, `pair`): only here.
const KNOWS: Way = Way { name: "knows, margin", made: |goal, pc| Tune::of(goal, false, |key| pc.own(key), PARTS), hears: hears_the_clock };
/// As the player has it.
const REACH: Way = Way { name: "knows, margin, reach", made: |goal, pc| Tune::of(goal, false, |key| pc.own(key), super::knows::Parts { reach: true, ..PARTS }), hears: hears_the_clock };
const PARTS: super::knows::Parts = super::knows::Parts { knows: true, margin: true, steps: false, reach: false };

fn hears_the_clock(tune: &mut Tune, name: &str, clock: f32) {
    tune.knows(name, super::knows::Signs { card_ms: Some(clock), ..Default::default() });
}

/// Every way that is counted. (Another set of switches is another line here.)
static WAYS: [Way; 3] = [AS_IT_IS, KNOWS, REACH];

/// Where the results go: nobody reads them, as the search is looked at itself.
const NOWHERE: &str = "";

/// Walks one tuning to its end. How many rounds it took, and how many seconds from the first step on.
fn play(tune: &mut Tune, street: &mut Street, hears: fn(&mut Tune, &str, f32)) -> (usize, f64) {
    let (mut steps, mut rounds) = (tune.steps(), 0);
    loop {
        let mut more = None;
        for step in &steps {
            match step {
                // (What lies between two rounds besides the waits: the word to the player, the pictures being there again.)
                Step::Tell(told) if told.nth > 1 => street.now += BETWEEN as f64 / 1000.0,
                Step::Wait(ms) => street.now += *ms as f64 / 1000.0,
                Step::Set(key, value) => street.set(key, value),
                Step::Measure(name, ms) => {
                    let (times, memory, clock) = street.round(*ms);
                    tune.takes(name, &times, Some(memory));
                    hears(tune, name, clock);
                    rounds += 1;
                }
                Step::Decide => more = Some(tune.decide(Path::new(NOWHERE)).unwrap()),
                _ => {}
            }
        }
        match more {
            Some(more) if !more.is_empty() => steps = more,
            _ => return (rounds, street.now),
        }
        assert!(rounds < 40, "it never ends");
    }
}

/// How many steps of each lever are taken, as the search counts them.
type Taken = Vec<usize>;

/// The same as numbers of the settings.
fn at(tune: &Tune, taken: &[usize]) -> At {
    let mut at = OWN;
    for (has, &taken) in tune.has.iter().zip(taken) {
        if let Some(step) = taken.checked_sub(1) {
            at.sets(has.lever.keys[0], has.steps[step].0);
        }
    }
    at
}

/// What they cost the picture, by the search's own weights.
fn cost(tune: &Tune, taken: &[usize]) -> f32 {
    tune.has.iter().zip(taken).map(|(has, &taken)| has.lever.weight * taken as f32).sum()
}

/// Every set there is for it, the best picture first.
fn every(tune: &Tune) -> Vec<Taken> {
    let mut all = vec![Taken::new()];
    for has in &tune.has {
        all = all.iter().flat_map(|taken| (0..=has.steps.len()).map(move |n| taken.iter().copied().chain([n]).collect::<Taken>())).collect();
    }
    all.sort_by(|a, b| cost(tune, a).total_cmp(&cost(tune, b)));
    all
}

/// What is counted over many tunings.
#[derive(Clone, Copy, Debug, Default)]
struct Counts {
    runs: u32,
    /// Some set reaches the goal; of those: it was reached, and truly; it said that the goal is not reached.
    can: u32,
    did: u32,
    gave_up: u32,
    /// It said that the goal is reached, and the player gets clearly less.
    untrue: u32,
    /// The goal was reached with a set that costs the picture more than another that would have done.
    too_much: u32,
    /// The player's own settings reach the goal; and were left alone.
    good: u32,
    alone: u32,
    /// Steps that were taken, and those of them that bring less than a hundredth more frames.
    taken: u32,
    for_nothing: u32,
    /// It named the limit, and it is the other one.
    named: u32,
    wrong: u32,
    /// Two runs on the same PC: how many such pairs, with another set, with another verdict.
    pairs: u32,
    other_set: u32,
    other_word: u32,
    rounds: usize,
    most_rounds: usize,
    seconds: f64,
}

impl Counts {
    fn with(self, o: &Counts) -> Counts {
        Counts {
            runs: self.runs + o.runs,
            can: self.can + o.can,
            did: self.did + o.did,
            gave_up: self.gave_up + o.gave_up,
            untrue: self.untrue + o.untrue,
            too_much: self.too_much + o.too_much,
            good: self.good + o.good,
            alone: self.alone + o.alone,
            taken: self.taken + o.taken,
            for_nothing: self.for_nothing + o.for_nothing,
            named: self.named + o.named,
            wrong: self.wrong + o.wrong,
            pairs: self.pairs + o.pairs,
            other_set: self.other_set + o.other_set,
            other_word: self.other_word + o.other_word,
            rounds: self.rounds + o.rounds,
            most_rounds: self.most_rounds.max(o.most_rounds),
            seconds: self.seconds + o.seconds,
        }
    }

    fn line(&self) -> String {
        let of = |a: u32, b: u32| format!("{:3.0} %", share(a, b));
        let each = f64::from(self.runs.max(1));
        format!(
            "reached {} | gave up {} | said yes, untrue {} | more than needed {} | good already, left alone {} | steps for nothing {} | wrong part {} of {} named | twice: other set {}, other word {} | {:.1} rounds, {:.0} s",
            of(self.did, self.can), of(self.gave_up, self.can), of(self.untrue, self.runs), of(self.too_much, self.did), of(self.alone, self.good), of(self.for_nothing, self.taken), of(self.wrong, self.named),
            of(self.named, self.runs), of(self.other_set, self.pairs), of(self.other_word, self.pairs), self.rounds as f64 / each, self.seconds / each
        )
    }
}

fn share(a: u32, b: u32) -> f64 {
    100.0 * f64::from(a) / f64::from(b.max(1))
}

/// "60 fps", "Best picture at 40 fps or more", and a screen of 120.
const GOALS: [u32; 3] = [40, 60, 120];

/// One PC with one goal, tuned many times.
struct Case {
    pc: &'static Pc,
    goal: u32,
    now: Measure,
    /// The best picture that reaches the goal; none: nothing does.
    best: Option<Taken>,
    found: BTreeMap<Taken, u32>,
    counts: Counts,
}

fn case(way: &Way, restless: Restless, which: usize, goal: u32, runs: u32) -> Case {
    let pc = &PCS[which];
    let fresh = (way.made)(goal, pc);
    let all = every(&fresh);
    let truths: BTreeMap<&Taken, Measure> = all.iter().map(|taken| (taken, pc.truth(at(&fresh, taken)))).collect();
    let best = all.iter().find(|taken| fresh.passes(&truths[*taken])).cloned();
    let (mut counts, mut found, mut last) = (Counts::default(), BTreeMap::new(), None);
    for run in 0..runs {
        let mut tune = (way.made)(goal, pc);
        let mut street = Street::new(pc, restless, which as u32 * 1_000_000 + goal * 500 + run + 1);
        let (rounds, seconds) = play(&mut tune, &mut street, way.hears);
        let taken = tune.taken();
        // (As its results say it: [`Tune::results`].)
        let after = if taken.iter().any(|&n| n > 0) { tune.checked.or(tune.now) } else { tune.before };
        let said = tune.passes(&after.expect("a round of what it found").m);
        let truth = truths[&taken];
        // (Five hundredths less than the goal are near enough to have said so.)
        let truly = truth.fps >= 0.95 * goal as f32 && truth.p99 <= 1.05 * 1.02 * 1000.0 / (LOW * goal as f32);
        let mut c = Counts { runs: 1, rounds, most_rounds: rounds, seconds, untrue: u32::from(said && !truly), ..Counts::default() };
        if let Some(best) = &best {
            let more = cost(&tune, &taken) - cost(&tune, best);
            (c.can, c.did, c.gave_up) = (1, u32::from(said && truly), u32::from(!said));
            c.too_much = u32::from(said && truly && more > 0.01);
            c.good = u32::from(best.iter().all(|&n| n == 0));
            c.alone = u32::from(c.good == 1 && taken.iter().all(|&n| n == 0));
        }
        for &(lever, step, _, _) in tune.tries.iter().filter(|(.., took)| *took) {
            let with = |n: usize| {
                let mut with = taken.clone();
                with[lever] = n;
                truths[&with].fps
            };
            c.taken += 1;
            c.for_nothing += u32::from(with(step + 1) < 1.01 * with(step));
        }
        c.named = u32::from(tune.limit.is_some());
        c.wrong = u32::from(tune.limit.zip(pc.limit()).is_some_and(|(says, is)| says != is));
        if let Some((set, word)) = last.replace((taken.clone(), said)).filter(|_| run % 2 == 1) {
            (c.pairs, c.other_set, c.other_word) = (1, u32::from(set != taken), u32::from(word != said));
        }
        *found.entry(taken).or_insert(0) += 1;
        counts = counts.with(&c);
    }
    Case { pc, goal, now: pc.truth(OWN), best, found, counts }
}

fn cases(way: &Way, restless: Restless, runs: u32) -> Vec<Case> {
    (0..PCS.len()).flat_map(|which| GOALS.map(|goal| case(way, restless, which, goal, runs))).collect()
}

fn sum(cases: &[Case]) -> Counts {
    cases.iter().fold(Counts::default(), |all, case| all.with(&case.counts))
}

#[test]
fn the_paper_pc_is_like_the_bench() {
    // An RTX 4070 at 2560x1440 with rays: 61 frames a second, a 1% low of 41 to 45, and a tenth more at Performance (4 to 13 hundredths in the runs).
    let bench = PCS.iter().find(|pc| (pc.card, pc.picture, pc.processor, pc.rays) == ("RTX 4070", QHD, GOOD, true)).unwrap();
    let (now, less) = (bench.truth(OWN), bench.truth(At { size: PROBE.2, ..OWN }));
    assert!((60.0..64.0).contains(&now.fps) && (39.0..45.0).contains(&(1000.0 / now.p99)), "{now:?}");
    assert!((1.04..1.16).contains(&(less.fps / now.fps)), "{less:?}");
    assert_eq!(bench.limit(), Some(Limit::Card));
    // Two rounds one after the other, and starts of the same settings, are as far apart as the logs have them.
    let (mut near, mut starts) = (Vec::new(), Vec::new());
    for seed in 0..60 {
        let mut street = Street::new(bench, AS_LOGGED, 99 + seed);
        street.now = 12.0;
        let first = super::steady(&street.round(10_000).0).unwrap();
        street.now += 4.5;
        let second = super::steady(&street.round(10_000).0).unwrap();
        near.push((first / second - 1.0).abs());
        starts.push(first);
    }
    near.sort_unstable_by(f32::total_cmp);
    starts.sort_unstable_by(f32::total_cmp);
    assert!((0.01..0.04).contains(&near[30]), "{}", near[30]);
    assert!(starts[6] < 58.0 && starts[54] > 64.0, "{} {}", starts[6], starts[54]);
    // What is kept for later goes with the first change of size, and stays away.
    let mut street = Street::new(bench, CALM, 1);
    let before = street.round(8_000).1[0] >> 20;
    street.set("upscaler_mode", "performance");
    street.set("upscaler_mode", "default");
    let after = street.round(8_000).1[0] >> 20;
    assert!((1_500..2_500).contains(&(before - after)), "{before} {after}");
}

/// The search against the forty PCs, a few times each. The bounds are what it does today, with room: a change of the search that makes it clearly worse
/// at one of these fails here, before anybody spends four minutes on it. Who makes it better may draw them closer.
#[test]
fn the_search_serves_forty_pcs() {
    for (restless, reached, gave_up, untrue, left_alone) in [(AS_LOGGED, 65.0, 28.0, 10.0, 80.0), (CALM, 70.0, 26.0, 5.0, 88.0)] {
        for way in &WAYS {
            let all = sum(&cases(way, restless, 6));
            let line = format!("{}, {}: {}", way.name, restless.name, all.line());
            assert!(share(all.did, all.can) >= reached && share(all.gave_up, all.can) <= gave_up, "{line}");
            assert!(share(all.untrue, all.runs) <= untrue && share(all.alone, all.good) >= left_alone, "{line}");
            assert!(share(all.wrong, all.named) <= 12.0, "{line}");
            // Never longer than the player was told.
            assert!(all.most_rounds <= 3 + super::MOST_TRIES + 1, "{line}");
        }
    }
}

/// What the further ways are for: more runs reach the goal and fewer give up than without it, on the same PCs with the same waves.
#[test]
fn the_further_ways_reach_the_goal_more_often() {
    for restless in [AS_LOGGED, CALM] {
        let [old, new] = [&AS_IT_IS, &REACH].map(|way| sum(&cases(way, restless, 6)));
        let lines = format!("{}\n{}\n{}", restless.name, old.line(), new.line());
        assert!(share(new.did, new.can) >= share(old.did, old.can) + 2.0 && share(new.gave_up, new.can) <= share(old.gave_up, old.can) - 2.0, "{lines}");
        assert!(share(new.untrue, new.runs) <= share(old.untrue, old.runs) + 1.5 && share(new.other_set, new.pairs) < share(old.other_set, old.pairs), "{lines}");
    }
}

/// The whole table, and the worst cases with what was found in them. (`2100` is two steps fewer people, one of the view, none of the textures and none of
/// the size.)
#[test]
#[ignore = "a table to read, not a check"]
fn the_table() {
    let text = |taken: &Taken| taken.iter().map(usize::to_string).collect::<String>();
    for restless in [AS_LOGGED, CALM] {
        for way in &WAYS {
            let cases = cases(way, restless, 40);
            println!("\n== {}, {}\n{}", way.name, restless.name, sum(&cases).line());
            let of: [(&str, fn(&Counts) -> f64); 4] = [
                ("gave up though it can be reached", |c| share(c.gave_up, c.can)),
                ("said yes, and it is not so", |c| share(c.untrue, c.runs)),
                ("took more of the picture than needed", |c| share(c.too_much, c.did)),
                ("named the wrong part", |c| share(c.wrong, c.named)),
            ];
            for (title, of) in of {
                println!("-- {title}");
                let mut worst: Vec<&Case> = cases.iter().filter(|case| of(&case.counts) > 0.0).collect();
                worst.sort_by(|a, b| of(&b.counts).total_cmp(&of(&a.counts)));
                for case in worst.iter().take(10) {
                    let mut found: Vec<_> = case.found.iter().collect();
                    found.sort_by_key(|(_, times)| std::cmp::Reverse(**times));
                    let found: Vec<String> = found.iter().take(5).map(|(taken, times)| format!("{} x{times}", text(*taken))).collect();
                    let best = case.best.as_ref().map_or("none".to_owned(), text);
                    println!("{:4.0} %  {}, goal {}: now {:.0} fps, 1% low {:.0}, limit {:?}; best {best}; found {}", of(&case.counts), case.pc.named(), case.goal, case.now.fps, 1000.0 / case.now.p99, case.pc.limit(), found.join(", "));
                }
            }
        }
    }
}
