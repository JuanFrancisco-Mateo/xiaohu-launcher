//! What an NVIDIA card's pack has beside the usual programs, each under a form of its own ([`super::PACKED`] to [`super::WIDE`]): the usual ones stay
//! as they are, and the renderer has a switch for each group (`render/nvidia.rs`). No other card's pack has any of it.
//!
//! * **Ours** (`shaders/nvidia`, from the translating engine, GPL-3.0-or-later): the ground's plants, things on bones and the leaves. They were
//!   measured on an RTX 4070 there. They take their views from the heap by the numbers in the tables, as the older ones in `shaders/replace` do, so each
//!   has binding data of its own.
//! * **Hidden groups** (the group `hidden` of the same folder, from the same engine): the title's two programs that choose which mesh groups are drawn, with a
//!   closer test behind the title's own against the depth of the same frame. They write what the card draws, so each names where all its words stand
//!   ([`WORDS`]) and is left out if the translation has one elsewhere.
//! * **Written anew** (the groups `light` and `surface` of the same folder, GPL-3.0-or-later): programs that take their views from the registers the
//!   translation has them in, and so run with its binding data. Each names the digest of the data it was compared with; beside another it is left out.
//! * **Wide builds** (`build_support/wide_loads.rs`): the same program with its raw views out of a table over the whole heap and with reads that name
//!   their alignment, which this maker's cards run up to four times as fast. For programs whose two builds were proved the same on data.
//! * **Pairs** that hand their 16-bit values on two in a number (`emit/pair_pack.rs`).
//!
//! Whatever does not fit the translation it stands for is left out, and the list of what is missing says why; the usual program runs.
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

use xiaohu_native_shader::emit::{self, HostShader, USER_GROUP_BASE, USER_ZERO, UserData, handed, pair_pack};
use xiaohu_native_shader::{Container, FourCC, HwStage, NativeProgram, RootType};

use super::{ASKS, Made, Missing, OWN, OWN_PAIR, OWN_PAIR_WIDE, PACKED, Stage, USUAL, WIDE, bindings, bound, by_program, each_program, guarded, native, ours, too_much};

include!(concat!(env!("OUT_DIR"), "/nvidia.rs"));

static PROGRAMS: LazyLock<Vec<Own>> = LazyLock::new(|| programs(include_bytes!(concat!(env!("OUT_DIR"), "/nvidia.bin"))));

/// A line of `shaders/nvidia/programs.txt`, compiled. A program that can ask for something stands here twice: as it is, and in the builds that ask.
struct Own {
    hash: u64,
    stage: &'static str,
    /// Its pair build hands on what a translated pixel program with halves two in a number takes; else what another one of ours does.
    words: bool,
    /// It is one of the builds that ask, which lie under forms of their own ([`ASKS`]). Of a pixel program: the one that takes what such a mesh program hands on.
    asks: bool,
    /// It asks how far the ground's plants are drawn, in the place of the host's nought ([`instead_of_nought`]).
    near: bool,
    /// The word in the place of the host's nought says whether its groups vote if they can come into the picture, what share of a far plant's leaves is
    /// left out, or both.
    votes: bool,
    /// The dword of `b0, space0` it takes the host's nought from. With something else there it would read other tables than its own.
    zero: Option<u32>,
    /// It binds what the usual form does, whose binding data has this digest.
    like: Option<&'static str>,
    code: Option<&'static [u8]>,
    pair: Option<&'static [u8]>,
    wide: Option<&'static [u8]>,
    /// The wide build of `pair`.
    pair_wide: Option<&'static [u8]>,
}

/// Where the programs of the group `hidden` read their user data: index, what fills it, the title's root parameter and the dword there. All of it: the list
/// of the tables, two of the root's constants, and the first group of the dispatch, which the engine's two dispatches of a kind differ in.
static WORDS: [(u64, [(u32, RootType, u8, u32); 4]); 2] = [
    (0x3b47_1c12_2be7_9b3e, [(4, RootType::Table, 0, 0), (5, RootType::Constants, 1, 0), (6, RootType::Constants, 1, 1), (8, RootType::Other(USER_GROUP_BASE), 0, 0)]),
    (0x4fb4_1636_9fc5_0b6e, [(4, RootType::Table, 0, 0), (5, RootType::Constants, 1, 0), (6, RootType::Constants, 1, 1), (9, RootType::Other(USER_GROUP_BASE), 0, 0)]),
];

/// Has a program of the group `hidden` ask in dword 0, which the title's leaves alone, whether the closer test is wanted. An error if a word it was written
/// for is not at its place in `user`. Any other program stays as it is.
fn ask_for_closer(hash: u64, user: &mut Vec<UserData>) -> Result<(), String> {
    let Some((_, words)) = WORDS.iter().find(|w| w.0 == hash) else { return Ok(()) };
    if let Some((index, root, slot, dword)) = words.iter().find(|w| !user.iter().any(|u| (u.index, u.root, u.slot, u.dword) == **w)) {
        return Err(format!("it takes word {index} from {root:?} {slot} at {dword}, which the translation does not have there"));
    }
    if user.iter().any(|u| u.index == 0) {
        return Err("the title has something in the word that asks for the closer test".to_owned());
    }
    user.push(UserData { index: 0, slot: 0, root: RootType::Other(bindings::USER_CLOSER), dword: 0 });
    Ok(())
}

/// What has to be known of all programs of the game before the first is made.
pub(crate) struct Around<'a> {
    /// The pixel programs that may stand behind a mesh program ([`super::behind_meshes`]).
    behind: &'a HashSet<u64>,
    /// The values of the pairs that are worth a packed form: those two programs of the game have, one handing them on and one taking them.
    tight: HashSet<Vec<pair_pack::Value>>,
}

impl<'a> Around<'a> {
    pub(crate) fn look(containers: &[(u64, &[u8])], behind: &'a HashSet<u64>, threads: usize) -> std::io::Result<Self> {
        let found = Mutex::new([HashSet::new(), HashSet::new()]);
        let look = |n: usize| {
            let container = containers[n].1;
            let outputs = match guarded(|| native(container)).map(|native| native.stage) {
                Ok(HwStage::Ms) => true,
                Ok(HwStage::Ps) => false,
                _ => return,
            };
            // (One that hands on too much has pairs of another kind already.)
            if outputs && too_much(container).unwrap_or(true) {
                return;
            }
            if let Ok(Some(values)) = guarded(|| pair_pack::worth(container, outputs).map_err(|e| e.to_string())) {
                found.lock().unwrap_or_else(|e| e.into_inner())[usize::from(outputs)].insert(values);
            }
        };
        each_program(containers.len(), &|n| containers[n].0, threads, &look, &|_| ())?;
        let [taken, mut tight] = found.into_inner().unwrap_or_else(|e| e.into_inner());
        tight.retain(|values| taken.contains(values));
        Ok(Self { behind, tight })
    }

    /// The further forms of program `hash`, whose usual ones are `usual`.
    pub(crate) fn beside(&self, hash: u64, container: &[u8], usual: &[Result<Made, Missing>]) -> Vec<Result<Made, Missing>> {
        let Some(first) = usual.iter().flatten().find(|m| m.form == USUAL && m.stage != Stage::Quad) else { return Vec::new() };
        let stage = first.stage;
        let missing = |what: &str, why: String| Missing { hash, stage: Some(stage), why: format!("{what}, for NVIDIA's cards: {why}") };
        let behind = self.behind.contains(&hash);
        let made = |code: Vec<u8>, bindings: Vec<u8>, form: u8| Made { hash, stage, bindings, code, ours: false, form };
        let mut out = Vec::new();

        let packed = self.packed(hash, container, first, behind).map(|one| one.map(|(code, layout)| made(code, layout, PACKED)));
        // (One may have two lines: a wide build of the older text, and another text that stands in the place. Or builds that ask, under forms of their own.)
        for own in PROGRAMS.iter().filter(|o| o.hash == hash && o.stage == name(stage)) {
            let host = || guarded(|| by_program(hash, || emit::with_unknown_rows(behind, || bound(false, || emit::translate(container)))).map_err(|e| e.to_string()));
            for (code, form) in [(own.code, OWN), (own.wide, WIDE)] {
                if let Some(code) = code {
                    let one = guarded(|| native(container)).and_then(|native| own.in_place(code, &native, stage, first, host, form == WIDE)).map(|(code, bindings)| made(code, bindings, form + own.further()));
                    // (The wide build of one that traces is nothing for a card that does not.)
                    out.extend(one.map(Some).or_else(|why| if why.is_empty() { Ok(None) } else { Err(missing(if form == WIDE { "the wide build" } else { "ours" }, why)) }).transpose());
                }
            }
            for (pair, alone, form) in [(own.pair, own.code, OWN_PAIR), (own.pair_wide, own.wide, OWN_PAIR_WIDE)] {
                if let Some(pair) = pair {
                    let translated = packed.as_ref().and_then(|p| p.as_ref().ok());
                    out.push(own.half(pair, alone, translated, stage).map(|layout| made(pair.to_vec(), layout, form + own.further())).map_err(|why| missing("ours for a pair", why)));
                }
            }
        }
        out.extend(packed.map(|p| p.map_err(|why| missing("halves two in a number", why))));
        out
    }

    /// The translation with its 16-bit values two in a number, and its [`layout`]; none where that is not worth it.
    fn packed(&self, hash: u64, container: &[u8], usual: &Made, behind: bool) -> Option<Result<(Vec<u8>, Vec<u8>), String>> {
        let outputs = usual.stage == Stage::Mesh;
        if usual.ours || !(outputs || usual.stage == Stage::Pixel) {
            return None;
        }
        let values = guarded(|| pair_pack::worth(container, outputs).map_err(|e| e.to_string())).ok()??;
        if !self.tight.contains(&values) {
            return None;
        }
        let make = || {
            let native = guarded(|| native(container))?;
            let translate = || by_program(hash, || emit::with_unknown_rows(behind, || bound(true, || emit::translate(container))));
            let host = pair_pack::with(|| guarded(|| translate().map_err(|e| e.to_string())))?;
            // (What it binds stands with the usual form.)
            if bindings::written(&host, &native, &[])? != usual.bindings {
                return Err("it binds something else than the usual form".to_owned());
            }
            Ok((host.dxil, layout(&values)))
        };
        Some(make())
    }
}

/// Says by which values the words of a form lie. It stands beside the form's code, where others have their binding data, and the renderer puts two
/// together only if they say the same.
fn layout(values: &[pair_pack::Value]) -> Vec<u8> {
    let mut all = blake3::Hasher::new();
    for (name, index, columns, kind, half) in values {
        all.update(name.as_bytes()).update(&[0]).update(&index.to_le_bytes()).update(&[*columns, *kind, u8::from(*half)]);
    }
    all.finalize().as_bytes()[..8].to_vec()
}

/// The columns a finished mesh program may write of each value of its own.
fn written(code: &[u8]) -> Result<Vec<(String, u32, u8)>, String> {
    let c = Container::parse(code).map_err(|e| e.to_string())?;
    let part = c.part(FourCC::OSG1).ok_or("it hands nothing on")?.data;
    let short = "its list of what it hands on is cut short";
    let word = |at: usize| part.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four"))).ok_or(short);
    let first = word(4)? as usize;
    let mut out = Vec::new();
    for at in (0..word(0)? as usize).map(|i| first + 32 * i) {
        let name = part.get(word(at + 4)? as usize..).and_then(|s| s.split(|&b| b == 0).next()).ok_or(short)?;
        // (Behind the columns it has: those it never writes.)
        let [columns, never, ..] = word(at + 24)?.to_le_bytes();
        if word(at + 12)? == 0 {
            out.push((String::from_utf8_lossy(name).to_ascii_lowercase(), word(at + 8)?, (columns & !never) >> columns.trailing_zeros().min(3)));
        }
    }
    Ok(out)
}

/// The values of its own a finished program hands on or takes.
fn values(code: &[u8], outputs: bool) -> Result<Vec<handed::Value>, String> {
    handed::declared(code, outputs).map_err(|e| e.to_string())
}

impl Own {
    /// How much further the numbers of its forms lie: those of the builds that ask are others.
    fn further(&self) -> u8 {
        if self.asks { ASKS } else { 0 }
    }

    /// `code` with what it binds, by the translation `host` makes. An error of no words: it is nothing for this card.
    fn in_place(
        &self,
        code: &[u8],
        native: &NativeProgram,
        stage: Stage,
        usual: &Made,
        host: impl FnOnce() -> Result<HostShader, String>,
        wide: bool,
    ) -> Result<(Vec<u8>, Vec<u8>), String> {
        if let Some(like) = self.like {
            // (The same registers with other views behind them would be another picture, so the names of the registers alone do not do.)
            let digest = blake3::hash(&usual.bindings).to_hex();
            if digest[..16] != *like {
                return Err(format!("it was compared with a usual form whose binding data has the digest {like}, and this has {}", &digest[..16]));
            }
            ours::binds_within(code, &usual.code)?;
            Self::hands_the_same(code, stage, usual)?;
            return Ok((code.to_vec(), usual.bindings.clone()));
        }
        let (mut host, structures) = match ours::of(self.hash, native.stage).filter(|_| self.code.is_none()) {
            // The wide build of the one in `shaders/replace` that the usual form is, with the structures its rays go through.
            Some(own) => {
                if own.is_without_rays() {
                    return Err(String::new());
                }
                own.put_into(host().or_else(|why| own.interface(native).map_err(|e| format!("{why}; {e}")))?)?
            }
            None => (ours::in_place(host()?, code)?, Vec::new()),
        };
        host.dxil = code.to_vec();
        if let Some(at) = self.zero
            && !host.user_data.iter().any(|u| u.index == at && u.root == RootType::Other(USER_ZERO))
        {
            return Err(format!("it takes the host's nought from word {at}, which the translation does not have there"));
        }
        if self.near && !instead_of_nought(&mut host.user_data, self.zero, bindings::USER_NEAR) {
            return Err("it asks how far plants are drawn, and the translation has no single word of nought to say so in".to_owned());
        }
        if self.votes && !instead_of_nought(&mut host.user_data, self.zero, bindings::USER_VOTE) {
            return Err("its groups vote, and the translation has no single word of nought to say whether they shall".to_owned());
        }
        ask_for_closer(self.hash, &mut host.user_data)?;
        Self::hands_the_same(code, stage, usual)?;
        let mut bindings = bindings::written(&host, native, &structures)?;
        if wide {
            bindings::with_heap_views(&mut bindings)?;
        }
        Ok((host.dxil, bindings))
    }

    /// What goes from one program to the other has to have the names and columns of the translation's.
    fn hands_the_same(code: &[u8], stage: Stage, usual: &Made) -> Result<(), String> {
        if matches!(stage, Stage::Mesh | Stage::Pixel) {
            let outputs = stage == Stage::Mesh;
            let (own, title) = (values(code, outputs)?, values(&usual.code, outputs)?);
            let (wanted, there) = if outputs { (&title, &own) } else { (&own, &title) };
            if let Some(v) = wanted.iter().find(|v| !there.contains(v)) {
                return Err(format!("a value between the two programs is another one: {v:?}"));
            }
        }
        Ok(())
    }

    /// Whether `pair` binds nothing that `alone`, ours that stands alone, does not, with whose binding data it runs, and hands on what `translated`, the translation of
    /// that form, does. Then its [`layout`], or nothing for the pair build of a leaf: two of those are put together by a list.
    fn half(&self, pair: &[u8], alone: Option<&[u8]>, translated: Option<&Made>, stage: Stage) -> Result<Vec<u8>, String> {
        ours::binds_within(pair, alone.ok_or("it has no form that stands alone")?)?;
        if !self.words {
            return Ok(Vec::new());
        }
        let translated = translated.ok_or("the translation has no such form to compare it with")?;
        let outputs = stage == Stage::Mesh;
        let (own, title) = (values(pair, outputs)?, values(&translated.code, outputs)?);
        if let Some(v) = title.iter().find(|v| !own.contains(v)) {
            return Err(format!("the translation hands on {v:?}, and ours does not"));
        }
        let own = written(pair)?;
        for (name, index, columns) in written(&translated.code)? {
            if !own.iter().any(|o| o.0 == name && o.1 == index && columns & !o.2 == 0) {
                return Err(format!("the translation writes columns {columns:#06b} of {name}{index}, and ours does not"));
            }
        }
        Ok(translated.bindings.clone())
    }
}

/// Gives the word of the host's nought at `at` to what a program of ours asks for (`what`), which leaves a part of it nought. False: it is not there once.
fn instead_of_nought(user: &mut [UserData], at: Option<u32>, what: u32) -> bool {
    let mut given = 0;
    for word in user.iter_mut().filter(|u| u.root == RootType::Other(USER_ZERO)) {
        if Some(word.index) != at {
            return false;
        }
        word.root = RootType::Other(what);
        given += 1;
    }
    given == 1
}

fn name(stage: Stage) -> &'static str {
    match stage {
        Stage::Mesh => "mesh",
        Stage::Pixel => "pixel",
        Stage::Compute => "compute",
        Stage::Vertex | Stage::Quad => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_there_once_and_has_what_its_group_needs() {
        let mut seen = HashSet::new();
        for o in PROGRAMS.iter() {
            // (No form twice: beside one that stands in a place there may be a wide build of another text.)
            for (form, there) in [(OWN, o.code.is_some()), (WIDE, o.wide.is_some())] {
                assert!(!there || seen.insert((o.hash, o.stage, form + o.further())), "{:016x} twice", o.hash);
            }
            // One that stands in a place has its own code; the others are there for their wide builds.
            assert!(o.code.is_some() || o.wide.is_some() && o.pair.is_none(), "{:016x}", o.hash);
            assert_eq!(o.zero.is_some(), o.stage != "compute" && o.like.is_none(), "{:016x}", o.hash);
            for code in [o.code, o.pair, o.wide, o.pair_wide].into_iter().flatten() {
                assert!(code.starts_with(b"DXBC"));
            }
        }
        assert_eq!(PROGRAMS.iter().filter(|o| o.code.is_some() && o.like.is_none()).count(), 42);
        assert!(PROGRAMS.iter().filter(|o| o.like.is_some()).all(|o| o.code.is_some() && o.pair.is_none() && o.wide.is_none()));
    }

    /// Every pair build of ours runs with the binding data of the one that stands alone.
    #[test]
    fn a_pair_build_of_ours_binds_what_the_other_does() {
        for o in PROGRAMS.iter() {
            if let Some(pair) = o.pair {
                assert_eq!(ours::binds_within(pair, o.code.unwrap()), Ok(()), "{:016x}", o.hash);
            }
            assert_eq!(o.pair_wide.is_some(), o.pair.is_some() && o.wide.is_some(), "{:016x}", o.hash);
            if let Some(pair) = o.pair_wide {
                assert_eq!(ours::binds_within(pair, o.wide.unwrap()), Ok(()), "{:016x}", o.hash);
            }
        }
        let [a, b] = [PROGRAMS.iter().find(|o| o.stage == "mesh").unwrap(), PROGRAMS.iter().find(|o| o.stage == "compute" && o.wide.is_some()).unwrap()];
        assert!(ours::binds_within(a.code.unwrap(), b.wide.unwrap()).is_err());
    }

    #[test]
    fn what_is_asked_for_takes_the_noughts_word_and_no_other() {
        let word = |root, index| UserData { index, slot: 0, root, dword: 0 };
        let (zero, near) = (RootType::Other(USER_ZERO), RootType::Other(bindings::USER_NEAR));
        let give = |all: &mut [UserData]| instead_of_nought(all, Some(17), bindings::USER_NEAR);
        let mut all = [word(RootType::Table, 8), word(zero, 17), word(RootType::Constants, 13)];
        assert!(give(&mut all));
        assert!([(RootType::Table, 8), (near, 17), (RootType::Constants, 13)].into_iter().zip(&all).all(|(a, b)| a == (b.root, b.index)));
        // At another place, not there, or there twice: another program than the one it was written for.
        assert!(!give(&mut [word(zero, 16)]) && !give(&mut [word(RootType::Table, 17)]) && !give(&mut [word(zero, 17), word(zero, 18)]));
        let near: Vec<u64> = PROGRAMS.iter().filter(|o| o.near).map(|o| o.hash).collect();
        assert_eq!(near, [0xa6a6_702e_5c2a_8ba9, 0xdf4b_2c77_98c1_4c90]);
        let voting: Vec<u64> = PROGRAMS.iter().filter(|o| o.votes).map(|o| o.hash).collect();
        assert_eq!(voting, [0xadc5_c689_b055_2cc2, 0x89a6_2261_7919_c92a, 0xfe66_0f2d_6d57_de76]);
    }

    /// Who asks for nothing runs a build that has no question in it: each that asks has another beside it, with the same builds of it and other code.
    #[test]
    fn beside_each_that_asks_there_is_one_that_does_not() {
        let asking: Vec<&Own> = PROGRAMS.iter().filter(|o| o.further() != 0).collect();
        assert_eq!(asking.len(), 8);
        for a in asking {
            let plain = PROGRAMS.iter().find(|o| o.hash == a.hash && o.stage == a.stage && o.further() == 0 && o.code.is_some()).expect("one that does not ask");
            for (asks, not) in [(a.code, plain.code), (a.pair, plain.pair), (a.wide, plain.wide), (a.pair_wide, plain.pair_wide)] {
                assert_eq!(asks.is_some(), not.is_some(), "{:016x}", a.hash);
                // (A pixel program that stands alone takes the plant's fade as a number in either build: of it the pair's build alone is another.)
                assert!(asks.is_none() || asks != not || a.stage == "pixel", "{:016x}", a.hash);
            }
            assert_ne!(a.pair, plain.pair, "{:016x}", a.hash);
            assert!(a.stage == "mesh" || !(a.near || a.votes), "{:016x}", a.hash);
            assert_eq!((a.words, a.zero), (plain.words, plain.zero));
        }
        assert!([OWN, OWN_PAIR, WIDE, OWN_PAIR_WIDE].iter().all(|form| form + ASKS > OWN_PAIR_WIDE));
    }

    /// A program that says what the card draws runs only where all it reads is where it was written for, and has a word of its own beside.
    #[test]
    fn the_programs_of_hidden_groups_want_their_words() {
        for (hash, words) in WORDS.iter().copied() {
            assert!(PROGRAMS.iter().any(|o| o.hash == hash && o.stage == "compute" && o.code.is_some() && o.wide.is_none()), "{hash:016x}");
            let all = words.map(|(index, root, slot, dword)| UserData { index, slot, root, dword }).to_vec();
            let mut right = all.clone();
            assert_eq!(ask_for_closer(hash, &mut right), Ok(()));
            assert!(right.len() == 5 && right[4].index == 0 && right[4].root == RootType::Other(bindings::USER_CLOSER));
            // (With something in that word already it is somebody else's.)
            assert!(ask_for_closer(hash, &mut right).is_err() && right.len() == 5);
            for i in 0..all.len() {
                let (mut moved, mut without) = (all.clone(), all.clone());
                moved[i].index += 20;
                without.remove(i);
                assert!(ask_for_closer(hash, &mut moved).is_err() && ask_for_closer(hash, &mut without).is_err());
                assert_eq!((moved.len(), without.len()), (4, 3));
            }
        }
        let mut none = Vec::new();
        assert!(ask_for_closer(7, &mut none).is_ok() && none.is_empty());
    }

    /// Any difference between two lists of values is another layout.
    #[test]
    fn a_layout_is_of_all_values() {
        let list = |half: bool, columns: u8, index: u32| vec![("color".to_owned(), 0, 4, 9, true), ("texcoord".to_owned(), index, columns, 9, half)];
        let all = [list(true, 4, 0), list(false, 4, 0), list(true, 3, 0), list(true, 4, 1)].map(|l| layout(&l));
        assert!(all.iter().all(|l| l.len() == 8) && (0..4).all(|i| (0..i).all(|j| all[i] != all[j])));
        assert_eq!(layout(&list(true, 4, 0)), all[0]);
    }

    /// Our mesh programs for a pair hand their words on in the elements a translation puts them in.
    #[test]
    fn a_pair_build_of_ours_has_words() {
        for o in PROGRAMS.iter().filter(|o| o.words) {
            let values = format!("{:?}", values(o.pair.expect("a pair build"), true).unwrap()).to_ascii_lowercase();
            assert!(values.contains("halves"), "{:016x}: {values}", o.hash);
        }
    }
}
