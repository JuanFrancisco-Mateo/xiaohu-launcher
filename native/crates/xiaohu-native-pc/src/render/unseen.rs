//! Textures nobody shows any more give way as soon as Windows moves something out of the card (`docs/PC_RENDER.md`, "A full card").
//!
//! They are kept up to the card's last gigabyte. A player's card (29 Dec 2026, 16 GB, 3840x2160) had 3.7 GB of them when Windows began to move out what was in
//! view, with 950 MiB free by its own word: the same draws took it 45 ms in place of 24, and nothing came back. What others hold of a card nobody tells us. So
//! what Windows does counts, and from then on more is left free until the game ends. A card nothing is moved out of keeps all of them.
//! `XIAOHU_NATIVE_KEPT_GIVE_WAY=0`: as before.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use super::strayed::{self, WORTH_A_WORD};

const MIB: u64 = 1 << 20;
/// So much more than what went out is left free. (With as much more than always free before, they are not what is in the way.)
const EASE: u64 = 512 * MIB;
/// While it is still out and there are some left to go: more by a step every ten seconds, or thirty once what was to be free is; so much at the most, and a
/// quarter of the card.
const STEP: u64 = 256 * MIB;
const AGAIN: u64 = 10_000;
const MOST: u64 = 3072 * MIB;
/// What is outside counts when it has been so for so long: that is two answers of the counter's ([`strayed`]), which is wrong for one now and then.
const HELD: u64 = 4_000;

pub(super) fn gives_way() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::system::ram::on("XIAOHU_NATIVE_KEPT_GIVE_WAY"))
}

/// The card at a look: what it has room for, how much of that is free, how much textures always leave free, and how much is kept for nobody.
#[derive(Clone, Copy)]
pub(super) struct Card {
    pub(super) room: u64,
    pub(super) free: u64,
    pub(super) usual: u64,
    pub(super) kept: u64,
}

impl Card {
    fn most(&self) -> u64 {
        MOST.min(self.room / 4)
    }
}

#[derive(Debug, Default)]
struct Eased {
    more: u64,
    raised: u64,
    /// What was outside while the card had room, or before there was a world (some hundred MiB at a start): that does not count.
    stood: u64,
    /// Since when more than that is outside, and since when less is.
    over: Option<u64>,
    under: Option<u64>,
}

impl Eased {
    /// One look, with `outside` bytes moved out. `world`: there is one. Whether something of ours is out for what we keep.
    fn look(&mut self, now: u64, outside: u64, world: bool, card: Card) -> bool {
        // (Once they gave way there is room, and what is still out is what they gave way for: from then on this only falls.)
        if self.more == 0 && (card.free >= card.usual + EASE || !world) {
            self.stood = self.stood.max(outside);
        }
        self.under = (outside < self.stood).then(|| self.under.unwrap_or(now));
        if self.under.is_some_and(|since| now.saturating_sub(since) >= HELD) {
            (self.stood, self.under) = (outside, None);
        }
        self.over = (outside >= self.stood + WORTH_A_WORD).then(|| self.over.unwrap_or(now));
        let Some(since) = self.over else { return false };
        let some = card.kept >= WORTH_A_WORD;
        if now.saturating_sub(since) < HELD || self.more == 0 && !some {
            return false;
        }
        if some {
            let wait = if card.free >= card.usual + self.more { 3 * AGAIN } else { AGAIN };
            if self.more == 0 {
                self.raised = now;
            } else if now.saturating_sub(self.raised) >= wait {
                (self.more, self.raised) = (self.more + STEP, now);
            }
            self.more = self.more.max(outside - self.stood + EASE).min(card.most());
        }
        true
    }

    /// So much is still out after the textures moved into new memory: that is something else, and nothing gives way for it any more.
    fn stays(&mut self, outside: u64) {
        (self.stood, self.over) = (self.stood.max(outside), None);
    }
}

static EASED: Mutex<(Eased, bool)> = Mutex::new((Eased { more: 0, raised: 0, stood: 0, over: None, under: None }, false));
static IN_THE_WAY: AtomicBool = AtomicBool::new(false);
static SAYS: Mutex<Says> = Mutex::new(Says { is_out: false, some: false, gives: false });

/// Milliseconds since the first question.
pub(super) fn now() -> u64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// [`Eased::stays`], for [`super::files_card`].
pub(super) fn stayed(outside: u64) {
    EASED.lock().unwrap_or_else(PoisonError::into_inner).0.stays(outside);
}

/// Then heaps with holes are emptied as fast as on a card that is short of memory: what goes leaves holes first.
pub(super) fn is_in_the_way() -> bool {
    IN_THE_WAY.load(Relaxed)
}

/// How much more than always they leave free. The heaps they lie in have `heaps` bytes, of which nobody has `spare`. (For the thread that looks after them,
/// four times a second.)
pub(super) fn left_free(card: Card, heaps: u64, spare: u64) -> u64 {
    if !gives_way() {
        return 0;
    }
    let outside = strayed::bytes();
    let mut eased = EASED.lock().unwrap_or_else(PoisonError::into_inner);
    let (of, was) = &mut *eased;
    let had = of.more;
    let is = of.look(now(), outside, super::frames::world_drawn(), card);
    let [out, free, more, stood] = [outside, card.free, of.more, of.stood].map(|bytes| bytes >> 20);
    if of.more != had {
        tracing::info!("PC renderer: Windows moved {out} MiB out of the card, with {free} MiB free: textures nobody shows leave {more} MiB more free from now on");
    }
    if std::mem::replace(was, is) && !is {
        tracing::info!("PC renderer: what Windows moved out of the card is back, or none of the textures: {out} MiB are outside ({stood} do not count), {free} MiB free");
    }
    // (Up to an eighth of their heaps are holes, which count as free and are no use to others.)
    let holes = heaps / 8;
    *SAYS.lock().unwrap_or_else(PoisonError::into_inner) = Says::of(is, of.more, card);
    IN_THE_WAY.store(is && hurries(card, of.more, spare, holes), Relaxed);
    if of.more == 0 { 0 } else { of.more + holes }
}

/// Whether something is still to go, or holes to be emptied.
fn hurries(card: Card, more: u64, spare: u64, holes: u64) -> bool {
    spare > holes || card.kept >= WORTH_A_WORD && card.free < card.usual + more
}

/// How it stands with what gives way, for [`Moves`]: something is out for what is kept, some of that is left, and more of it will go.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Says {
    is_out: bool,
    some: bool,
    gives: bool,
}

impl Says {
    fn of(is_out: bool, more: u64, card: Card) -> Says {
        let some = card.kept >= WORTH_A_WORD;
        Says { is_out: is_out && more > 0, some, gives: is_out && some && more < card.most() }
    }
}

pub(super) fn says() -> Says {
    *SAYS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// When the files' textures move into new memory to bring back what Windows moved out ([`super::files_card`]). Each time that is gigabytes.
#[derive(Debug, Default)]
pub(super) struct Moves {
    /// So much stayed out the last time: that is something else. And since when less is out.
    stayed: u64,
    under: Option<u64>,
    /// None before then, unless much more goes out.
    rests: u64,
    /// It was in vain once, and is tried once more with so much free.
    again: Option<u64>,
}

impl Moves {
    const RESTS: u64 = 180_000;

    /// Whether they should. `usual`: from so much outside on, and with so much free.
    /// On a full card new memory pushes others out, so they wait as long as there are some nobody shows, which can make the room (on cards of 6 and 8 GB, as a
    /// rule, there are none). And once some gave way Windows may stop well below the usual and leave out what it has, so it is worth it for less: at 160 MiB a
    /// player's frames took twice as long.
    pub(super) fn wanted(&mut self, now: u64, outside: u64, free: u64, usual: [u64; 2], says: Says) -> bool {
        self.under = (outside < self.stayed).then(|| self.under.unwrap_or(now));
        if self.under.is_some_and(|since| now.saturating_sub(since) >= if gives_way() { HELD } else { 0 }) {
            (self.stayed, self.under) = (outside, None);
        }
        let [much, room] = usual;
        outside >= self.stayed + if says.is_out { WORTH_A_WORD } else { much }
            && free >= if says.some { room.max(1280 * MIB) } else { room }
            && (now >= self.rests || outside >= self.stayed + much)
            && (!says.gives || self.again.is_none_or(|least| free >= least))
    }

    /// They did, for `before` bytes outside. Whether what is out now is something else. (Not when nothing came back while more can give way: then there was
    /// too little room by Windows' reckoning.)
    pub(super) fn ended(&mut self, now: u64, before: u64, outside: u64, free: u64, says: Says) -> bool {
        if outside + WORTH_A_WORD > before && says.gives && self.again.is_none() {
            self.again = Some(free + EASE);
            return false;
        }
        *self = Moves { stayed: outside, under: None, rests: if gives_way() { now + Self::RESTS } else { 0 }, again: None };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `log`: (outside, free) every so many milliseconds, with 3.5 GB kept on a card of 16 GB, whatever gives way.
    fn play(step: u64, log: &[(u64, u64)]) -> Vec<u64> {
        let mut of = Eased::default();
        let look = |(n, &(outside, free)): (usize, &(u64, u64))| {
            of.look(n as u64 * step, outside * MIB, true, Card { room: 14_913 * MIB, free: free * MIB, usual: 1024 * MIB, kept: 3500 * MIB });
            of.more / MIB
        };
        log.iter().enumerate().map(look).collect()
    }

    /// A player's log from 23:54:19 on, as if nothing of it had helped.
    #[test]
    fn they_give_way_when_something_is_moved_out() {
        let log = [(0, 951), (64, 966), (96, 948), (96, 940), (160, 924), (160, 995), (160, 950), (256, 908), (256, 900), (384, 853), (384, 850), (384, 846), (320, 885)];
        assert_eq!(play(5_000, &log), [0, 0, 608, 608, 864, 864, 1120, 1120, 1376, 1376, 1632, 1632, 1888]);
    }

    /// Five minutes of a card where what gives way is free, and where Windows moves things out while less than `line` MiB are and brings them back when more
    /// are. The counter is read every three seconds. What is left free more, is free, is kept and is outside in the end.
    fn circle(line: u64, [room, usual, mut free, mut kept]: [u64; 4]) -> [u64; 4] {
        let (mut of, mut outside, mut said) = (Eased::default(), 0u64, 0);
        for quarter in 0..1200 {
            if quarter % 12 == 0 {
                said = outside;
            }
            of.look(quarter * 250, said * MIB, true, Card { room: room * MIB, free: free * MIB, usual: usual * MIB, kept: kept * MIB });
            let gives = if of.more == 0 { 0 } else { (usual + of.more / MIB).saturating_sub(free).min(kept).min(32) };
            (kept, free) = (kept - gives, free + gives);
            outside = if free < line { (outside + 16).min(384) } else { outside.saturating_sub(16) };
        }
        [of.more / MIB, free, kept, outside]
    }

    #[test]
    fn they_go_on_until_what_went_is_back() {
        let card = [14_900, 1024, 950, 3500];
        assert_eq!(circle(0, card), [0, 950, 3500, 0], "nothing is moved out");
        assert_eq!(circle(1_100, card), [896, 1920, 2530, 0], "the first is enough");
        // Others hold more of the card: there is room by Windows' word, and still something out.
        assert_eq!(circle(2_600, card), [1664, 2688, 1762, 0]);
        assert_eq!(circle(9_000, card), [3072, 4096, 354, 384], "and not for ever");
        // A card of 24 GB, where they always leave more free.
        assert_eq!(circle(3_600, [22_300, 3337, 3337, 9000]), [896, 4233, 8104, 0]);
    }

    /// Eight minutes of a card where nothing comes back but by a move, which takes 40 s, and only when `line` MiB are free at its end: then all but `other`.
    /// `wobbles`: every second answer of the counter's is 64 MiB too little. As [`circle`], and how often they moved.
    fn with_moves(line: u64, most: u64, other: u64, wobbles: bool, [room, mut free, mut kept]: [u64; 3]) -> [u64; 5] {
        #[derive(PartialEq)]
        enum Is {
            Still,
            Wanted(u64),
            Moving(u64, u64),
            Over(u64, u64),
        }
        let (mut of, mut moves, mut is) = (Eased::default(), Moves::default(), Is::Still);
        let (mut outside, mut said, mut times) = (0u64, 0u64, 0);
        for quarter in 0..8 * 240 {
            let now = quarter * 250;
            if quarter % 12 == 0 {
                said = if wobbles && quarter % 24 == 0 { outside.saturating_sub(64) } else { outside } * MIB;
            }
            let card = Card { room: room * MIB, free: free * MIB, usual: 1024 * MIB, kept: kept * MIB };
            let says = Says::of(of.look(now, said, true, card), of.more, card);
            let wanted = matches!(is, Is::Still | Is::Wanted(_)) && moves.wanted(now, said, card.free, [192 * MIB, 384 * MIB], says);
            is = match is {
                Is::Still if wanted => Is::Wanted(now),
                Is::Wanted(_) if !wanted => Is::Still,
                Is::Wanted(since) if now - since >= 10_000 => {
                    times += 1;
                    Is::Moving(now, said)
                }
                Is::Moving(since, before) if now - since >= 40_000 => {
                    outside = if free >= line { other } else { outside };
                    Is::Over(now, before)
                }
                Is::Over(since, before) if now - since >= 10_000 => {
                    if moves.ended(now, before, said, card.free, says) {
                        of.stays(said);
                    }
                    Is::Still
                }
                other => other,
            };
            let gives = if of.more == 0 { 0 } else { (1024 + of.more / MIB).saturating_sub(free).min(kept).min(32) };
            (kept, free) = (kept - gives, free + gives);
            if free < line && !matches!(is, Is::Over(..)) {
                outside = (outside + 16).min(most);
            }
        }
        [of.more / MIB, free, kept, outside, times]
    }

    #[test]
    fn a_little_that_stays_out_is_fetched_back_too() {
        assert_eq!(with_moves(1_100, 96, 0, false, [14_900, 950, 3500]), [864, 1888, 2562, 0, 1]);
        assert_eq!(with_moves(0, 0, 0, false, [14_900, 950, 3500]), [0, 950, 3500, 0, 0], "nothing went out");
    }

    /// Others hold much of the card: the first move comes too early and brings nothing. That does not end it.
    #[test]
    fn a_move_in_vain_is_tried_once_more_with_more_room() {
        assert_eq!(with_moves(2_600, 384, 0, false, [14_900, 950, 3500]), [2176, 3200, 1250, 0, 2]);
        assert_eq!(with_moves(9_000, 384, 0, false, [14_900, 950, 3500]), [2432, 3456, 994, 384, 2], "and not again and again");
        assert_eq!(with_moves(700, 384, 0, false, [7_083, 600, 0]), [0, 600, 0, 384, 1], "nothing to give");
    }

    /// 128 MiB are none of the textures, and the counter does not always say the same.
    #[test]
    fn textures_do_not_move_again_for_what_wobbles() {
        for wobbles in [false, true] {
            assert_eq!(with_moves(1_100, 384, 128, wobbles, [14_900, 950, 3500]), [1408, 2432, 2018, 128, 1], "{wobbles}");
        }
        // After a move there is a rest, unless much more goes out.
        let (mut moves, usual) = (Moves::default(), [192 * MIB, 384 * MIB]);
        let says = Says { is_out: true, some: true, gives: true };
        assert!(moves.ended(0, 384 * MIB, 128 * MIB, 1_900 * MIB, says));
        assert_eq!([179_000, 180_000].map(|now| moves.wanted(now, 192 * MIB, 1_900 * MIB, usual, says)), [false, true]);
        assert!(moves.wanted(1_000, 320 * MIB, 1_900 * MIB, usual, says));
    }

    /// 128 MiB are none of the textures: when those have moved it is still out.
    #[test]
    fn what_is_still_out_after_a_move_does_not_count() {
        let card = |free: u64| Card { room: 14_900 * MIB, free: free * MIB, usual: 1024 * MIB, kept: 2500 * MIB };
        let mut of = Eased::default();
        assert!(!of.look(0, 384 * MIB, true, card(900)) && of.look(4_000, 384 * MIB, true, card(900)));
        of.stays(128 * MIB);
        assert!((5..200).all(|second| !of.look(second * 1000, 128 * MIB, true, card(1_950))) && of.more == 896 * MIB);
        // More than that is something new.
        assert!(!of.look(200_000, 192 * MIB, true, card(1_950)));
        assert!(of.look(204_000, 192 * MIB, true, card(1_950)));
        // Nothing hurries once so much is free as is to be, and the holes are empty.
        let hurry = [(1_900, 0), (1_950, 0), (1_950, 600)].map(|(free, spare)| hurries(card(free), 896 * MIB, spare * MIB, 500 * MIB));
        assert_eq!(hurry, [true, false, true]);
    }

    #[test]
    fn where_nothing_is_kept_nothing_changes() {
        assert_eq!(circle(1_100, [7_083, 1024, 300, 0]), [0, 300, 0, 384]);
        // Textures move with as much free as ever there, and with more where some can still make room.
        let wanted = |some: bool, free: u64| Moves::default().wanted(0, 200 * MIB, free * MIB, [192 * MIB, 384 * MIB], Says { some, ..Says::default() });
        assert_eq!([wanted(false, 383), wanted(false, 384), wanted(true, 1_279), wanted(true, 1_280)], [false, true, false, true]);
    }

    #[test]
    fn a_card_with_room_keeps_all_of_them() {
        // A drive of ours with 800 MiB free and nothing outside; three starts, on a card with room; and what stood outside then and stays there.
        assert_eq!(play(5_000, &[(0, 1_914), (0, 974), (0, 819), (63, 819), (0, 796)]), [0; 5]);
        assert_eq!(play(5_000, &[(288, 13_055), (624, 9_569), (1_072, 13_238), (0, 9_686)]), [0; 4]);
        assert_eq!(play(5_000, &[(288, 13_055), (288, 1_400), (340, 900), (352, 900), (352, 900)]), [0, 0, 0, 0, 576]);
        // One answer of the counter's that is wrong, three seconds long: too much, and too little.
        let answers = |of: &[u64]| of.iter().flat_map(|&outside| [(outside, 900); 12]).collect::<Vec<_>>();
        assert_eq!(play(250, &answers(&[0, 224, 0, 0])).last(), Some(&0));
        let stands = [vec![(288, 5_000); 12], answers(&[288, 200, 288, 288, 288])].concat();
        assert_eq!(play(250, &stands).last(), Some(&0));
    }

    /// The counter begins to say something while the first world loads, and the card is full by then.
    #[test]
    fn what_is_outside_before_there_is_a_world_does_not_count() {
        let (mut of, card) = (Eased::default(), Card { room: 11_000 * MIB, free: 900 * MIB, usual: 1024 * MIB, kept: 500 * MIB });
        for quarter in 0..200 {
            assert!(!of.look(quarter * 250, if quarter < 12 { 0 } else { 288 * MIB }, quarter >= 40, card));
        }
    }
}
