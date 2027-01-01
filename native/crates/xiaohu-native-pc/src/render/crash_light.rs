//! The start after a lost card, lighter (`XIAOHU_NATIVE_PC_LIGHT_WATCH=1`, off by itself; `docs/PC_RENDER.md`, "Switches for a look").
//!
//! That start has Windows keep every command of every list ([`super::by_windows`]), and the card needs about a fifth longer for a frame all the while
//! (`settings::watch_next_start`: four players' runs, 8 to 50 % more). With it the driver's second thread is off (`scribe.rs`), and every indirect draw
//! has a copy in front of it ([`super::sized`]). The cards that are lost are Radeons for the most part, and one that is lost at every other start has
//! every other start slow.
//!
//! With the switch that start keeps the address the card could not read, which costs next to nothing, and has marks of our own in the place of
//! Windows' record, as a run with `XIAOHU_NATIVE_RECORD` has them: around every draw and dispatch while the game loads and for the first minutes of the
//! world, where most cards were lost, and few from then on ([`super::light`]). Those marks ran on every Radeon a player sent a record of. In two of those
//! records the frames a second rise by 5 and by 14 % where the marks become few; nobody has measured the few.
//!
//! What is lost: once the marks are few, a lost card names the draws into the same targets and not the one draw, and never the size of an indirect
//! draw. A driver whose lists cannot write the marks leaves the address alone (the log says so).
//!
//! It takes no turns in play: Windows is told what to keep before there is a device.
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// So long in the world the marks are many: as long as a record has them (`record.rs`, `MANY_MARKS`).
const MANY: Duration = Duration::from_secs(120);
/// So often it is looked whether that is over.
const LOOK: Duration = Duration::from_secs(2);

/// `XIAOHU_NATIVE_PC_LIGHT_WATCH=1`.
pub(super) fn asked() -> bool {
    xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_LIGHT_WATCH")
}

/// What is kept: the address the card could not read, Windows' record of the commands, marks of our own. `wanted`: the first two as they are without
/// this ([`super::wanted`]); `by_itself`: this is the start after a loss and nobody said what to keep (no `XIAOHU_NATIVE_D3D12_DRED`, no record of the
/// run, which has its own marks). `asked` is asked nowhere else: no other start reads the switch.
pub(super) fn of(wanted: [bool; 2], by_itself: bool, asked: impl FnOnce() -> bool) -> [bool; 3] {
    if by_itself && wanted == [true; 2] && asked() { [true, false, true] } else { [wanted[0], wanted[1], false] }
}

/// Whether the marks become few now: the world has been drawn for [`MANY`]. `since`: when it was first seen drawn.
fn is_time(in_the_world: bool, since: &mut Option<Instant>, now: Instant) -> bool {
    in_the_world && now.duration_since(*since.get_or_insert(now)) >= MANY
}

/// The marks are ours in this start: somebody has to make them few when the first minutes of the world are over. (A record's own thread does that
/// where there is one. Without this thread they stay many: slower, and right.)
pub(super) fn begins() {
    // (A process that only compiles draws no world.)
    if super::super::prepare::only_compiles().is_some() {
        return;
    }
    let looks = || {
        let mut world = None;
        loop {
            std::thread::sleep(LOOK);
            if super::GONE.load(Relaxed) {
                return;
            }
            if is_time(super::super::frames::world_drawn(), &mut world, Instant::now()) {
                super::light();
                tracing::info!(
                    "PC renderer: the light watch after a lost card: from here on a mark at each change of targets and at every eighth dispatch, not at every draw \
                     (XIAOHU_NATIVE_PC_LIGHT_WATCH=1)"
                );
                return;
            }
        }
    };
    if let Err(why) = std::thread::Builder::new().name("pc-light-watch".into()).spawn(looks) {
        tracing::warn!("PC renderer: the light watch after a lost card keeps a mark at every draw for all of this start: {why}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without the switch, and in every start that is not the one after a loss, all is as it was; there nobody reads the switch.
    #[test]
    fn only_the_start_after_a_loss_is_lighter_and_only_where_it_is_asked() {
        // The start after a loss, nobody said anything: with the switch the address and our marks, without it Windows' record as ever.
        assert_eq!(of([true; 2], true, || true), [true, false, true]);
        assert_eq!(of([true; 2], true, || false), [true, true, false]);
        // Any other start, and one where somebody said what to keep: as `wanted` has it, whatever the switch would say.
        for wanted in [[false; 2], [true, false], [true; 2]] {
            assert_eq!(of(wanted, false, || unreachable!("no other start reads the switch")), [wanted[0], wanted[1], false], "{wanted:?}");
        }
        // (A start after a loss that keeps nothing or the address alone is none this was made for.)
        assert_eq!([of([false; 2], true, || true), of([true, false], true, || true)], [[false; 3], [true, false, false]]);
        // Never Windows' record and our marks at once: the marks would be counted twice.
        for (wanted, by_itself, asked) in [([true; 2], true, true), ([true; 2], true, false), ([true; 2], false, false), ([true, false], true, true)] {
            let kept = of(wanted, by_itself, || asked);
            assert!(!(kept[1] && kept[2]), "{wanted:?} {by_itself} {asked}");
        }
    }

    #[test]
    fn the_marks_are_few_after_the_first_minutes_of_the_world() {
        let (began, mut since) = (Instant::now(), None);
        // While the game loads nothing counts, however long it takes.
        assert!(!is_time(false, &mut since, began) && !is_time(false, &mut since, began + 10 * MANY) && since.is_none());
        let world = began + 10 * MANY;
        assert!(!is_time(true, &mut since, world) && since == Some(world));
        assert!(!is_time(true, &mut since, world + MANY - LOOK));
        assert!(is_time(true, &mut since, world + MANY));
        // (A menu in between stops nothing that has begun.)
        assert!(!is_time(false, &mut since, world + 2 * MANY) && is_time(true, &mut since, world + 2 * MANY));
    }
}
