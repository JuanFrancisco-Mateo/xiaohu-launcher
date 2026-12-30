//! On a full card the files' textures the card reads least of leave it by our own hand, before Windows takes any (`XIAOHU_NATIVE_TEXTURES_LEAVE=1`, off until
//! runs have shown it; `docs/PC_RENDER.md`, "A full card").
//!
//! With `XIAOHU_NATIVE_TEXTURE_HEAT` Windows is only told which to take first ([`super::files_heat`]). Here they go into ordinary memory, a heap at a time, and
//! what is hot stays or comes back. That is the older way of [`super::limit::set_beside`], but it begins and ends by itself, and by another number: Windows
//! moves things out while hundreds of MiB are free by its own word, so what counts is what it has moved out ([`super::strayed`]). As much less, and
//! [`CLOSE`] beside that, is in use from then on ([`Way::line`]). If that does not help, all of it comes back and is left alone for a while.
//!
//! Nothing loses detail for it, and what lists still read stays where it is until they are through. (That textures leave a full card by how much is read of them, and
//! the 64 MiB that stay free, are after another project: `native/NOTICE.md`.)
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use super::strayed::WORTH_A_WORD;

const MIB: u64 = 1 << 20;
/// So much stays free below the line.
const CLOSE: u64 = 64 * MIB;
/// The line falls by so much at a time at the most, when something was outside for so long (more than one answer of the counter), and not again sooner than that.
const STEP: u64 = 128 * MIB;
const LASTS: u64 = 4_000;
const APART: u64 = 10_000;
/// A step helped if so much less is outside after it. After two in a row that did not all is as before for so long.
const HELPED: u64 = 32 * MIB;
const RESTS: u64 = 300_000;
/// Nothing has to have been outside for so long before the line goes back, by so much and so often: the other program may be gone.
const CALM: u64 = 120_000;
const BACK: u64 = 64 * MIB;
const BACK_EVERY: u64 = 30_000;
/// Textures come back when there is room for them and so much more, and not sooner than so long after their heap was made.
const COMFORT: i64 = 160 << 20;
pub(super) const STAYS: Duration = Duration::from_secs(30);
/// A hot one that has just come may take so much of what is to stay free: the coldest heap leaves for it a quarter of a second later.
const LENT: i64 = 64 << 20;
/// No more than so much lies out there; and a heap of the larger kind.
const MOST: u64 = 768 * MIB;
const ONE: u64 = 32 * MIB;

pub(super) const SWITCH: &str = "XIAOHU_NATIVE_TEXTURES_LEAVE";

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(SWITCH) && !crate::panels::on_wine();
        if on {
            let how = if super::files_heat::on() { "" } else { ", but without XIAOHU_NATIVE_TEXTURE_HEAT=1 the emptiest heaps go and not the coldest" };
            tracing::info!("PC renderer: on a full card textures the card reads least of leave it before Windows takes any (XIAOHU_NATIVE_TEXTURES_LEAVE=1){how}");
        }
        on
    })
}

#[derive(Debug, Default)]
struct Way {
    /// So much may be in use, and [`CLOSE`] less is aimed for. Nought: Windows takes nothing.
    line: u64,
    /// Since when something is outside, and since when nothing.
    since: Option<u64>,
    calm: Option<u64>,
    /// No step before then; what was outside at the last one; how many did not help; and the line before the first.
    next: u64,
    last: Option<u64>,
    vain: u32,
    before: u64,
}

impl Way {
    /// The card at `now` (milliseconds): `used` bytes of the `room` there is, and `outside` ones that Windows moved out.
    fn look(&mut self, now: u64, [used, room]: [u64; 2], outside: u64) {
        let over = used.saturating_sub(room);
        if outside < WORTH_A_WORD && over < CLOSE {
            (self.since, self.last, self.vain) = (None, None, 0);
            let calm = *self.calm.get_or_insert(now);
            if self.line > 0 && now.saturating_sub(calm) >= CALM {
                self.line += BACK;
                self.calm = Some(now - CALM + BACK_EVERY);
                if self.line >= room {
                    self.line = 0;
                }
            }
            return;
        }
        self.calm = None;
        let since = *self.since.get_or_insert(now);
        if now.saturating_sub(since) < LASTS || now < self.next {
            return;
        }
        if self.last.is_none() {
            self.before = self.line;
        }
        let helped = self.last.is_none_or(|was| outside + HELPED <= was) || over >= CLOSE;
        self.vain = if helped { 0 } else { self.vain + 1 };
        if self.vain >= 2 {
            (self.line, self.next, self.vain, self.last) = (self.before, now + RESTS, 0, None);
            return;
        }
        let is = used.min(room);
        let from = if self.line == 0 { is } else { self.line.min(is + CLOSE) };
        self.line = from.saturating_sub(outside.max(over).clamp(WORTH_A_WORD, STEP)).max(CLOSE);
        (self.last, self.next) = (Some(outside), now + APART);
    }
}

/// What is left until some leave (below nought: what is over), with `beside` bytes out there already.
fn left_by(line: u64, [used, room]: [u64; 2], beside: u64) -> i64 {
    let most = if line == 0 { room } else { line.min(room) };
    let left = most as i64 - CLOSE as i64 - used as i64;
    held(left, beside + ONE <= MOST)
}

/// What is left where no more `may` leave: nothing is over then, whatever is in use.
fn held(left: i64, may: bool) -> i64 {
    if may { left } else { left.max(0) }
}

/// So many bytes of heaps lie beside the card, with those that were made since that was looked at.
static OUT: AtomicU64 = AtomicU64::new(0);

fn adds(out: &AtomicU64, bytes: u64) -> bool {
    out.fetch_update(Relaxed, Relaxed, |was| Some(was.saturating_add(bytes)).filter(|&is| is <= MOST)).is_ok()
}

/// Whether a heap of so many bytes may be made beside the card. (What has just come may ask for one as well, between two looks: [`MOST`] holds for all.)
pub(super) fn takes(bytes: u64) -> bool {
    !on() || super::limit::is_asked_for() || adds(&OUT, bytes)
}

static WAY: Mutex<Way> = Mutex::new(Way { line: 0, since: None, calm: None, next: 0, last: None, vain: 0, before: 0 });
static LINE: AtomicU64 = AtomicU64::new(0);

/// The card now, and how many bytes of heaps lie beside it: what is left until some have to leave. (Four times a second, from who looks after the textures.)
pub(super) fn look(card: [u64; 2], beside: u64) -> i64 {
    let [used, room] = card;
    if room == 0 {
        return i64::MAX;
    }
    OUT.store(beside, Relaxed);
    let outside = if super::frames::world_drawn() { super::strayed::bytes() } else { 0 };
    let wants = outside >= WORTH_A_WORD || used.saturating_sub(room) >= CLOSE;
    // (They go into the PC's memory: only while enough of that stays free for everybody else.)
    let has = super::limit::ordinary_has(ONE);
    static SAID: AtomicBool = AtomicBool::new(false);
    if wants && !has && !SAID.swap(true, Relaxed) {
        let free = crate::system::ram::now().map_or(0, |ram| ram.free.min(ram.promise));
        tracing::info!("PC renderer: the card is full, but no textures leave it while less than 2 GB of the PC's memory are free ({} MiB are; said once)", free >> 20);
    }
    let line = {
        let mut way = WAY.lock().unwrap_or_else(PoisonError::into_inner);
        if has || !wants {
            way.look(super::unseen::now(), card, outside);
        }
        way.line
    };
    let was = LINE.swap(line, Relaxed);
    if was != line {
        tracing::info!(
            "PC renderer: Windows has {} MiB outside the card with {} of {} MiB in use: {} ({} MiB of textures are beside it by our own hand)",
            outside >> 20,
            used >> 20,
            room >> 20,
            match line {
                0 => "all textures may lie on it again".into(),
                _ => format!("textures leave it, the coldest first, until {} are in use (it was {})", line.saturating_sub(CLOSE) >> 20, was.saturating_sub(CLOSE) >> 20),
            },
            beside >> 20
        );
    }
    held(left_by(line, card, beside), has)
}

/// Textures leave the card now.
pub(super) fn active() -> bool {
    LINE.load(Relaxed) != 0
}

pub(super) fn lent() -> i64 {
    if active() { LENT } else { 0 }
}

/// How much more than they need has to be free before they come back; `usual`: where the player asked for it.
pub(super) fn comfort(usual: i64) -> i64 {
    if on() && !super::limit::is_asked_for() { COMFORT } else { usual }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: u64 = 8_192 * MIB;
    const HEAP: u64 = 32 * MIB;

    #[test]
    fn it_is_off_and_a_card_with_room_is_left_alone() {
        if std::env::var_os("XIAOHU_NATIVE_TEXTURES_LEAVE").is_none() {
            assert!(!on() && !active() && lent() == 0 && comfort(7) == 7);
        }
        let mut way = Way::default();
        (0..100).for_each(|n| way.look(n * 250, [7_000 * MIB, ROOM], 0));
        assert_eq!((way.line, left_by(0, [7_000 * MIB, ROOM], 0) / MIB as i64), (0, 1_128));
        // One wrong answer of the counter, which stands for three seconds, is none.
        (0..12).for_each(|n| way.look(25_000 + n * 250, [7_000 * MIB, ROOM], 900 * MIB));
        way.look(28_000, [7_000 * MIB, ROOM], 0);
        assert_eq!(way.line, 0);
    }

    #[test]
    fn as_much_leaves_as_windows_took_and_no_more_than_so_much() {
        let mut way = Way::default();
        let card = [7_400 * MIB, ROOM];
        way.look(0, card, 96 * MIB);
        way.look(3_999, card, 96 * MIB);
        assert_eq!(way.line, 0);
        way.look(4_000, card, 96 * MIB);
        assert_eq!((way.line / MIB, left_by(way.line, card, 0) / MIB as i64), (7_304, -160));
        assert_eq!(left_by(way.line, card, MOST), 0, "there is enough out there");
        // Not again at once, and never more than a step.
        way.look(13_999, card, 900 * MIB);
        assert_eq!(way.line / MIB, 7_304);
        // More than the limit itself counts without a word of Windows'.
        let mut way = Way::default();
        (0..2).for_each(|n| way.look(n * 4_000, [8_400 * MIB, ROOM], 0));
        assert_eq!(way.line, ROOM - STEP);
    }

    #[test]
    fn without_memory_in_the_pc_nothing_leaves_and_never_more_than_so_much() {
        assert_eq!([held(-160, true), held(-160, false), held(40, false)], [-160, 0, 40]);
        // The last heap that fits, and the one after it.
        let card = [7_400 * MIB, ROOM];
        assert!(left_by(7_304 * MIB, card, MOST - HEAP) < 0 && left_by(7_304 * MIB, card, MOST - HEAP + 1) == 0);
        let out = AtomicU64::new(MOST - 40 * MIB);
        assert!(adds(&out, HEAP) && !adds(&out, HEAP) && adds(&out, 8 * MIB) && !adds(&out, 1));
        assert_eq!(out.load(Relaxed), MOST);
        assert!(ONE == HEAP && (on() || takes(u64::MAX)), "off it is in nobody's way");
    }

    /// Ten minutes of a card: the heaps that left and came back, bytes beside it in the end, and the most Windows had outside after the first minute.
    fn play(real: impl Fn(u64) -> u64, needs: impl Fn(u64) -> u64, vain: bool) -> [u64; 4] {
        let (mut way, mut beside, mut seen, mut went, mut came, mut most) = (Way::default(), 0, 0, 0, 0, 0);
        for now in (0..600_000).step_by(250) {
            let used = needs(now) * MIB - beside;
            let outside = if vain { 300 * MIB } else { used.saturating_sub(real(now) * MIB).next_multiple_of(HEAP) };
            if now % 3_000 == 0 {
                seen = outside;
            }
            way.look(now, [used, ROOM], seen);
            let left = left_by(way.line, [used, ROOM], beside);
            if way.line > 0 && left < 0 {
                (beside, went) = (beside + HEAP, went + 1);
            } else if left >= COMFORT + HEAP as i64 && beside > 0 {
                (beside, came) = (beside - HEAP, came + 1);
            }
            most = if now > 60_000 { most.max(outside / MIB) } else { 0 };
        }
        [went, came, beside / MIB, most]
    }

    #[test]
    fn windows_takes_hardly_anything_then_and_textures_do_not_go_to_and_fro() {
        // 200 MiB too many: the coldest go once, and now and then it is tried whether there is room again.
        let [went, came, beside, most] = play(|_| 7_300, |_| 7_500, false);
        assert!(went <= 16 && came <= 8 && (192..=320).contains(&beside) && most <= 96, "{went} {came} {beside} {most}");
        // What is in use goes up and down by 200 MiB all the time: hardly six heaps a minute.
        let [went, came, ..] = play(|_| 7_300, |now| 7_350 + (now / 20_000 % 2) * 200, false);
        assert!(went + came <= 90, "{went} {came}");
        // Another program goes: all of them come back.
        let [_, _, beside, _] = play(|now| if now < 180_000 { 7_200 } else { 8_192 }, |_| 7_500, false);
        assert_eq!(beside, 0);
        // It does not help: they come back too, and it is tried seldom.
        let [went, came, beside, _] = play(|_| 0, |_| 7_500, true);
        assert!(went <= 30 && came == went && beside == 0, "{went} {came} {beside}");
    }
}
