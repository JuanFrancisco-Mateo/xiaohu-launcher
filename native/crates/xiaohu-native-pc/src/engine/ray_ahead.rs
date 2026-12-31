//! What rays can hit is fetched out of memory before the engine goes through it (`XIAOHU_NATIVE_PC_RAY_AHEAD=1`; off until it is measured).
//!
//! In every frame with rays one of the recording jobs goes through all of the engine's things that rays could hit, some thousands, one after the other
//! ([`GATHERS`]). Of each it reads the thing, then its model, then behind three more pointers whether the model has a structure for rays, and where its
//! parts stand. The processor cannot know the next address before it has the last, and little of it is in its cache: others found about half of the job's 5 ms
//! spent standing there, on a processor with much cache. One with 16 MiB of it finds less.
//!
//! So the list is gone through first, in small blocks: one round over a block asks for the first lines of all of its things, the next reads those and
//! asks for what they point to, and so on to the end of the chain. The reads of a round overlap, and the engine finds the lines there. A request ([`ask`])
//! cannot fail and changes nothing. The reads in between are only ones the engine makes right afterwards on this very thread, under the same conditions, as
//! its code has them at the places named here.
//!
//! The idea is NOTICE#27's; the code is our own, after the engine's.
use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::time::Instant;

use super::parts::{RAY_AHEAD, RAY_GATHER};
use crate::title::get;

/// `fn(scene)`, and its one call.
const GATHERS: usize = 0x326_1FD0;
const CALL: (usize, [u8; 5]) = (0x16E_FAB6, [0xE8, 0x15, 0x25, 0xB7, 0x01]);
/// The number of the frame that is drawn (`+0x32622c7` asks for it).
const FRAME: usize = 0x77A_E494;

/// The scene's two lists, first the one that is gone through first: where the pointer is and where the count (`+0x32626dd`).
const LISTS: [[usize; 2]; 2] = [[0xB0, 0xAC], [0xA0, 0x9C]];
/// An entry is three words, the first the thing.
const ENTRY: usize = 24;
const TOO_MANY: u32 = 1 << 16;

// In a thing.
const MODEL: usize = 0x8;
/// The frame it was seen in, and its number among those seen, all bits if it has none: else it is passed over (`+0x3262714`).
const SEEN: usize = 0x10;
const NUMBER: usize = 0xC0;
const KIND: usize = 0x138;
/// People and cars have parts. Where those stand is in the thing itself or behind another pointer, as a bit says (`+0x32642ba`).
const PARTS_IN: usize = 0x298;
const PARTS_BEHIND: usize = 0x220;
const PARTS_BIT: (usize, u8) = (0x33D, 0x10);
const STAND: usize = 0x90;
/// In a model, the way to its structure (`+0x32629a9`): this, and two pointers more. The last may be nought, and so may the first.
const STRUCTURE: usize = 0x50;
const HAS_ONE: usize = 0x31;

/// As many as the processor can have on their way at once, more or less.
const BLOCK: usize = 12;

/// Whether the engine reads the model's way to a structure for this kind: the others have functions of their own (`+0x32628cd`), and of 0xd and 0x10 some
/// are passed over before (`+0x3262732`).
fn reads_model(kind: u8) -> bool {
    !matches!(kind, 0x0 | 0x1 | 0x8 | 0xD | 0x10 | 0x15 | 0x19)
}

/// The processor is to have this line, if there is one.
#[inline(always)]
fn ask(at: usize) {
    // SAFETY: an address without memory is passed over.
    unsafe { _mm_prefetch::<_MM_HINT_T0>(at as *const i8) }
}

/// Goes through some neighbouring entries.
///
/// # Safety
/// `things`: out of a list the engine is about to go through on this thread in frame `frame`; nought is none.
#[inline]
unsafe fn block(things: &mut [usize], frame: u32) {
    let mut model = [0usize; BLOCK];
    let mut parts = [0usize; BLOCK];
    for &t in things.iter() {
        for line in [0, NUMBER, KIND] {
            ask(t.wrapping_add(line));
        }
    }
    // SAFETY (all of it): by contract, and each read is the engine's own.
    unsafe {
        for (n, t) in things.iter_mut().enumerate() {
            if *t == 0 || get::<u32>(*t + SEEN) != frame || get::<u32>(*t + NUMBER) == u32::MAX {
                *t = 0;
                continue;
            }
            let kind = get::<u8>(*t + KIND);
            if reads_model(kind) {
                model[n] = get(*t + MODEL);
                ask(model[n]);
                ask(model[n].wrapping_add(STRUCTURE));
            }
            if matches!(kind, 0x6 | 0x1B) {
                // (For the next round: that it has some.)
                parts[n] = *t;
                for line in [PARTS_IN, PARTS_BEHIND, PARTS_BIT.0] {
                    ask(*t + line);
                }
            }
        }
        for n in 0..things.len() {
            if model[n] != 0 {
                model[n] = get(model[n] + STRUCTURE);
                ask(model[n]);
            }
            if parts[n] != 0 {
                let t = parts[n];
                let behind = get::<u8>(t + PARTS_BIT.0) & PARTS_BIT.1 == 0;
                parts[n] = if behind { get(t + PARTS_BEHIND) } else { 0 };
                ask(if behind { parts[n].wrapping_add(STAND) } else { get(t + PARTS_IN) });
            }
        }
        for n in 0..things.len() {
            if model[n] != 0 {
                model[n] = get(model[n]);
                ask(model[n]);
            }
            if parts[n] != 0 {
                ask(get(parts[n] + STAND));
            }
        }
        for &on in model[..things.len()].iter().filter(|&&on| on != 0) {
            ask(get::<usize>(on).wrapping_add(HAS_ONE));
        }
    }
}

/// How many entries there are.
///
/// # Safety
/// `scene`: one of the engine's that it goes through next on this thread.
unsafe fn go_ahead(scene: usize, frame: u32) -> u64 {
    let mut entries = 0;
    for [list, count] in LISTS {
        // SAFETY: by contract.
        let (list, count) = unsafe { (get::<usize>(scene + list), get::<u32>(scene + count)) };
        if list == 0 || count > TOO_MANY {
            continue;
        }
        entries += u64::from(count);
        for first in (0..count as usize).step_by(BLOCK) {
            let len = BLOCK.min(count as usize - first);
            // SAFETY: entries of the list.
            let mut things: [usize; BLOCK] = std::array::from_fn(|n| if n < len { unsafe { get(list + (first + n) * ENTRY) } } else { 0 });
            // SAFETY: by contract.
            unsafe { block(&mut things[..len], frame) };
        }
    }
    entries
}

static BASE: AtomicUsize = AtomicUsize::new(0);
/// Since the last line, without and with it: times, entries, microseconds ahead and in the engine's function.
static TOOK: [[AtomicU64; 4]; 2] = [const { [const { AtomicU64::new(0) }; 4] }; 2];

unsafe extern "system" fn gathers(scene: usize) -> usize {
    let (base, on, began) = (BASE.load(Acquire), RAY_AHEAD.works(), Instant::now());
    // SAFETY: the engine's own scene and number, right before it goes through the one with the other.
    let entries = if on { unsafe { go_ahead(scene, get(base + FRAME)) } } else { 0 };
    let ahead = began.elapsed();
    // SAFETY: the function this stands in for, with its argument.
    let answer = unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(usize) -> usize>(base + GATHERS)(scene) };
    let engines = began.elapsed() - ahead;
    for (sum, n) in TOOK[usize::from(on)].iter().zip([1, entries, ahead.as_micros() as u64, engines.as_micros() as u64]) {
        sum.fetch_add(n, Relaxed);
    }
    answer
}

/// For the log: what it took since the last time.
pub(crate) fn line() -> Option<String> {
    let [without, with] = [0, 1].map(|on: usize| {
        let [times, entries, ahead, engines] = [0, 1, 2, 3].map(|n: usize| TOOK[on][n].swap(0, Relaxed) as f64);
        (times > 0.0).then(|| (entries / times, ahead / times / 1000.0, engines / times / 1000.0))
    });
    let with = with.map(|(entries, ahead, engines)| format!("{engines:.2} ms behind {ahead:.2} ms of fetching {entries:.0} things"));
    let without = without.map(|(_, _, engines)| format!("{engines:.2} ms without that"));
    let said: Vec<_> = [with, without].into_iter().flatten().collect();
    (!said.is_empty()).then(|| format!("what rays can hit was gathered in {}", said.join(", ")))
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    // (Without rays the scene rests: `ray_scene`.)
    if !crate::render::finds_with_rays() || !RAY_AHEAD.wanted() {
        return;
    }
    if RAY_GATHER.is_in_place() {
        tracing::info!("the engine: what rays can hit is not fetched ahead, for a walk of our own gathers it");
        return;
    }
    BASE.store(base, Release);
    // SAFETY: by contract; the bytes are compared, and ours takes and gives what the engine's does.
    match unsafe { xiaohu_native_loader::call_site(base + CALL.0, &CALL.1, gathers as *const () as usize) } {
        Ok(()) => RAY_AHEAD.is_there("what rays can hit is fetched before the engine gathers it"),
        Err(e) => RAY_AHEAD.is_not(&e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_is_of_the_function_named() {
        let away = i32::from_le_bytes(CALL.1[1..].try_into().unwrap());
        assert_eq!((CALL.1[0], (CALL.0 + 5).wrapping_add_signed(away as isize)), (0xE8, GATHERS));
    }

    /// Room with words in it, which stays.
    fn room(words: &[(usize, u64)]) -> usize {
        let mut all = vec![0u64; 0x80];
        for &(at, word) in words {
            // SAFETY: inside the room.
            unsafe { all.as_mut_ptr().cast::<u8>().add(at).cast::<u64>().write_unaligned(word) };
        }
        all.leak().as_ptr() as usize
    }

    /// An address without memory stands wherever the engine would not read: the test would end with a fault there.
    #[test]
    fn nothing_is_read_that_the_engine_does_not_read() {
        const NOW: u32 = 9;
        const NEVER: u64 = 0x18;
        let end = room(&[]) as u64;
        let way = room(&[(0, room(&[(0, end)]) as u64)]) as u64;
        let model = |to: u64| room(&[(STRUCTURE, to)]) as u64;
        let thing = |seen: u32, number: u32, kind: u8, model: u64, more: &[(usize, u64)]| {
            let at = room(&[(MODEL, model), (SEEN, seen.into()), (NUMBER, number.into()), (KIND, kind.into()), (PARTS_BEHIND, NEVER), (PARTS_IN, NEVER)]);
            for &(place, word) in more {
                // SAFETY: inside the room made just now, which nobody else has yet.
                unsafe { ((at + place) as *mut u64).write_unaligned(word) };
            }
            at
        };
        let things = [
            thing(NOW, 0, 3, model(way), &[]),
            // Its way ends at once, or at the last step.
            thing(NOW, 1, 3, model(0), &[]),
            thing(NOW, 1, 4, model(room(&[(0, room(&[]) as u64)]) as u64), &[]),
            // Not seen, without a number, and kinds that are not asked.
            thing(NOW - 1, 1, 3, NEVER, &[]),
            thing(NOW, u32::MAX, 6, NEVER, &[]),
            thing(NOW, 1, 0x19, NEVER, &[]),
            thing(NOW, 1, 0x10, NEVER, &[]),
            // With parts, in the thing and behind a pointer, and one whose pointer is nought.
            thing(NOW, 1, 6, model(way), &[(PARTS_BIT.0, PARTS_BIT.1.into())]),
            thing(NOW, 1, 0x1B, model(way), &[(PARTS_BEHIND, room(&[(STAND, NEVER)]) as u64)]),
            thing(NOW, 1, 0x1B, model(0), &[(PARTS_BEHIND, 0)]),
            0,
        ];
        for lens in [[0, 0], [1, 0], [BLOCK, BLOCK + 1], [205, 61]] {
            let lists = lens.map(|len: usize| (0..len).flat_map(|n| [things[n % things.len()], usize::MAX, usize::MAX]).collect::<Vec<_>>());
            let mut words = Vec::new();
            for (([list, count], len), entries) in LISTS.into_iter().zip(lens).zip(&lists) {
                words.push((list, if len == 0 { 0 } else { entries.as_ptr() as u64 }, 8));
                words.push((count, len as u64, 4));
            }
            let mut scene = [0u8; 0x100];
            for (at, word, bytes) in words {
                scene[at..at + bytes].copy_from_slice(&word.to_le_bytes()[..bytes]);
            }
            // SAFETY: a scene of the test's.
            assert_eq!(unsafe { go_ahead(scene.as_ptr() as usize, NOW) }, (lens[0] + lens[1]) as u64);
        }
        // Not a list: a count nobody has.
        let mut scene = [0u8; 0x100];
        scene[0xB0..0xB8].copy_from_slice(&NEVER.to_le_bytes());
        scene[0xAC..0xB0].copy_from_slice(&u32::MAX.to_le_bytes());
        // SAFETY: as above.
        assert_eq!(unsafe { go_ahead(scene.as_ptr() as usize, NOW) }, 0);
    }
}
