//! A watch over the memory of structures for rays, for whoever changes how they come to be or where they lie (`XIAOHU_NATIVE_RAY_WATCH=1`; without it nothing is
//! kept and nobody is asked).
//!
//! It says at once, and not seconds later by a card that is lost, when
//!
//! * the memory of a structure is free for others while a list that uses it may still run;
//! * rays begin in a scene (a structure of instances) that names a structure whose memory is free, or another's by now;
//! * rays begin in a scene that may name a place a structure has left, after that place was given to others (`XIAOHU_NATIVE_RT_SMALL_FILES`);
//! * memory is dealt out that still belongs to somebody.
//!
//! A list uses a structure if it builds or copies it, has it among the instances of a scene, or has rays begin in such a scene. So of each it is known when the
//! youngest list was begun that does, and whoever knows the lists is asked whether the card is through with all that were begun by then.
//!
//! `1` looks into the scenes of few instances alone ([`FEW`]): the engine leaves off building some of these and goes on having rays begin in them. `2` looks into
//! all of them, which takes milliseconds of each frame.
//!
//! What it does not see: pieces the engine deals out of its own stretch again at once. It does that by its own books and in the order of one queue.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use super::super::field::FRAMES;

/// So long one that was given back is remembered, for scenes that name it: longer than any stays that nobody builds or reads.
const REMEMBERED: u64 = 1200;
/// With `XIAOHU_NATIVE_RAY_WATCH=1` scenes of so many instances are looked into, and no larger ones.
const FEW: u32 = 64;
/// So many findings are written down one by one.
const SAID: u64 = 40;

/// One structure, from the moment it has memory until nobody can name it any more.
#[derive(Clone, Debug)]
struct One {
    /// No other has this number, whatever address it goes by.
    id: u64,
    address: u64,
    at: u64,
    bytes: u64,
    /// When the youngest list was begun that uses it, and what that does.
    used: Option<(Instant, &'static str)>,
    /// Given back in which frame; its memory is free for others since then.
    since: u64,
    free: bool,
    /// The engine has dealt its memory out again since. Whoever names it still does so in front of that, by the engine's own order.
    again: bool,
}

impl One {
    fn lies_over(&self, at: u64, bytes: u64) -> bool {
        self.at < at + bytes && at < self.at + self.bytes
    }

    fn is_used(&mut self, began: Instant, what: &'static str) {
        if self.used.is_none_or(|(before, _)| before <= began) {
            self.used = Some((began, what));
        }
    }
}

/// What a scene was built of.
#[derive(Default)]
struct Scene {
    /// Their addresses and numbers, and where they lay as it was built.
    of: Vec<(u64, u64, u64)>,
    /// They are known to be used by the lists that were begun up to then.
    known: Option<Instant>,
}

#[derive(Default)]
struct Books {
    now: u64,
    ids: u64,
    /// Those that belong to somebody, by their addresses.
    here: HashMap<u64, One>,
    gone: Vec<One>,
    scenes: HashMap<u64, Scene>,
    /// Which one lies at a place, by its number. (One that was made smaller lies at two, until the first is given to others.)
    places: HashMap<u64, u64>,
}

impl Books {
    fn comes(&mut self, address: u64, at: u64, bytes: u64) {
        self.ids += 1;
        let one = One { id: self.ids, address, at, bytes, used: None, since: 0, free: false, again: false };
        self.scenes.remove(&address);
        self.places.insert(at, one.id);
        self.here.insert(address, one);
    }
}

/// See the module.
#[derive(Default)]
pub(in crate::render) struct Watch {
    books: Mutex<Books>,
    found: AtomicU64,
    /// Scenes of more instances are not looked into.
    most: u32,
}

#[cfg(test)]
thread_local! {
    /// Structures made on this thread are watched.
    pub(in crate::render) static TEST_WATCH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn most_of(said: Option<&str>) -> Option<u32> {
    match said?.trim() {
        "1" => Some(FEW),
        "2" => Some(u32::MAX),
        _ => None,
    }
}

impl Watch {
    pub(super) fn asked() -> Option<Watch> {
        #[cfg(test)]
        if TEST_WATCH.get() {
            return Some(Watch { most: u32::MAX, ..Watch::default() });
        }
        let most = most_of(std::env::var("XIAOHU_NATIVE_RAY_WATCH").ok().as_deref())?;
        tracing::info!("PC renderer: the memory of structures for rays is watched, and scenes of up to {most} instances are looked into (XIAOHU_NATIVE_RAY_WATCH)");
        Some(Watch { most, ..Watch::default() })
    }

    /// Whether somebody is to say what a scene of so many instances names ([`Self::scene`]). Else it is one of geometry to the watch ([`Self::builds`]).
    pub(in crate::render) fn looks_into(&self, instances: u32) -> bool {
        instances <= self.most
    }

    fn books(&self) -> MutexGuard<'_, Books> {
        self.books.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn says(&self, found: impl IntoIterator<Item = String>) {
        for what in found {
            let n = self.found.fetch_add(1, Relaxed) + 1;
            if n <= SAID {
                tracing::error!("PC renderer: structures for rays: {what} (finding {n})");
            }
        }
    }

    /// How often something was found.
    pub(in crate::render) fn found(&self) -> u64 {
        self.found.load(Relaxed)
    }

    pub(super) fn line(&self) -> String {
        let b = self.books();
        format!("; watched: {} there, {} given back lately, {} scenes, {} findings (0 is right)", b.here.len(), b.gone.len(), b.scenes.len(), self.found())
    }

    /// A structure that goes by `address` has these bytes from here on. They were free, so nobody uses them.
    pub(super) fn taken(&self, address: u64, at: u64, bytes: u64) {
        let mut found = Vec::new();
        {
            let mut b = self.books();
            let now = b.now;
            b.gone.retain(|one| {
                let over = one.lies_over(at, bytes);
                // (One frame off is no finding: it may have been given back just as that was counted, here and where its memory is dealt out.)
                if over && !one.free && one.since + FRAMES > now + 1 {
                    found.push(format!("{address:#x} gets memory of {:#x}, which was given back a moment ago", one.address));
                }
                !over
            });
            if let Some(one) = b.here.values().find(|one| one.lies_over(at, bytes)) {
                found.push(format!("{address:#x} gets memory that belongs to {:#x}", one.address));
            }
            b.comes(address, at, bytes);
        }
        self.says(found);
    }

    /// The engine deals out a piece of its own stretch. What lay there may be used by lists in front of the one that will build here: that is the engine's order.
    pub(super) fn dealt(&self, address: u64, bytes: u64) {
        let mut b = self.books();
        b.gone.iter_mut().filter(|one| one.lies_over(address, bytes)).for_each(|one| one.again = true);
        b.comes(address, address, bytes);
    }

    pub(super) fn given_back(&self, address: u64) {
        let mut b = self.books();
        let now = b.now;
        b.scenes.remove(&address);
        if let Some(one) = b.here.remove(&address) {
            b.gone.push(One { since: now, ..one });
        }
    }

    /// It lies somewhere else from here on. Scenes from before name the place it had, which stays its own until [`Self::leaves`].
    pub(super) fn moved(&self, address: u64, at: u64, bytes: u64) {
        let mut b = self.books();
        let Books { here, places, .. } = &mut *b;
        if let Some(one) = here.get_mut(&address) {
            (one.at, one.bytes) = (at, bytes);
            places.insert(at, one.id);
        }
    }

    /// A place one has moved away from goes to others: no scene that names it is to have rays from here on.
    pub(in crate::render) fn leaves(&self, at: u64) {
        self.books().places.remove(&at);
    }

    /// The list that was begun then does something with a structure.
    pub(in crate::render) fn uses(&self, address: u64, began: Instant, what: &'static str) {
        if let Some(one) = self.books().here.get_mut(&address) {
            one.is_used(began, what);
        }
    }

    /// The list that was begun then builds one of geometry. (A scene that was there before is none any more.)
    pub(in crate::render) fn builds(&self, address: u64, began: Instant) {
        self.books().scenes.remove(&address);
        self.uses(address, began, "builds it");
    }

    /// The list that was begun then builds a scene of the structures at these addresses. (One that is not there is left out of it by the list of places.)
    pub(in crate::render) fn scene(&self, address: u64, named: impl Iterator<Item = u64>, began: Instant) {
        let mut all: Vec<u64> = named.collect();
        all.sort_unstable();
        all.dedup();
        let mut b = self.books();
        let mut of = Vec::with_capacity(all.len());
        for at in all {
            // (One given back lately stands in the list of places until its memory is free.)
            let Books { here, gone, .. } = &mut *b;
            if let Some(one) = here.get_mut(&at).or_else(|| gone.iter_mut().rev().find(|one| one.address == at && !one.free && !one.again)) {
                one.is_used(began, "builds a scene of it");
                of.push((at, one.id, one.at));
            }
        }
        if let Some(one) = b.here.get_mut(&address) {
            one.is_used(began, "builds it");
        }
        b.scenes.insert(address, Scene { of, known: None });
    }

    /// The list that was begun then has rays begin in a scene.
    pub(in crate::render) fn traced(&self, address: u64, began: Instant) {
        let mut found = Vec::new();
        {
            let mut b = self.books();
            let Books { here, gone, scenes, places, .. } = &mut *b;
            if let Some(one) = here.get_mut(&address) {
                one.is_used(began, "has rays begin in it");
            }
            // (A list has rays begin in the same scene many times, and that has thousands.)
            let Some(scene) = scenes.get_mut(&address).filter(|scene| scene.known.is_none_or(|known| known < began)) else { return };
            scene.known = Some(began);
            for &(name, id, at) in &scene.of {
                match here.get_mut(&name).filter(|one| one.id == id).or_else(|| gone.iter_mut().find(|one| one.id == id)) {
                    // (Rays in front of what the engine builds there next.)
                    Some(one) if one.again => {}
                    Some(one) if one.free => found.push(format!("rays begin in the scene {address:#x}, which names {name:#x}: its memory is free for others ({} bytes)", one.bytes)),
                    Some(one) => {
                        one.is_used(began, "has rays go through it");
                        if places.get(&at) != Some(&id) {
                            found.push(format!("rays begin in the scene {address:#x}, which may name {name:#x} where it lay once, at {at:#x}: that is free, or another's"));
                        }
                    }
                    None => found.push(format!("rays begin in the scene {address:#x}, which names what lay at {name:#x} and is another's by now")),
                }
            }
        }
        // (A scene has thousands: one is enough.)
        self.says(found.into_iter().take(1));
    }

    /// A frame that counts is over: the memory of what was given back long enough ago is free from here on. (Said in front of whoever makes it so.) `through`: the card
    /// is through with every list that was begun by then.
    pub(in crate::render) fn frame(&self, through: impl Fn(Instant) -> bool) {
        let mut found = Vec::new();
        {
            let mut b = self.books();
            b.now += 1;
            let Books { now, gone, places, .. } = &mut *b;
            gone.retain_mut(|one| {
                if !one.free && one.since + FRAMES <= *now {
                    one.free = true;
                    if places.get(&one.at) == Some(&one.id) {
                        places.remove(&one.at);
                    }
                    if let Some((began, what)) = one.used
                        && !through(began)
                    {
                        found.push(format!("the memory of {:#x} is free for others, and a list that {what} may still run", one.address));
                    }
                }
                one.since + REMEMBERED > *now
            });
        }
        self.says(found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const A: u64 = 0x1000;
    const B: u64 = 0x2000;
    const SCENE: u64 = 0x9000;

    /// Times lists were begun at.
    fn times() -> [Instant; 3] {
        let first = Instant::now();
        [0, 10, 20].map(|ms| first + Duration::from_millis(ms))
    }

    /// Structures at [`A`] and [`B`] and a scene of both, by the list begun at `began`.
    fn world(began: Instant) -> Watch {
        let w = Watch::default();
        for at in [A, B, SCENE] {
            w.taken(at, at, 0x1000);
        }
        w.builds(A, began);
        w.builds(B, began);
        // (Twice the same, and one nobody has.)
        w.scene(SCENE, [A, B, A, 0x5000].into_iter(), began);
        w.traced(SCENE, began);
        w
    }

    fn frames(w: &Watch, n: u64, through: impl Fn(Instant) -> bool + Copy) {
        (0..n).for_each(|_| w.frame(through));
    }

    #[test]
    fn it_is_off_unless_somebody_asks() {
        assert_eq!([None, Some(""), Some("0"), Some("yes")].map(most_of), [None; 4]);
        assert_eq!([Some("1"), Some(" 2 ")].map(most_of), [Some(64), Some(u32::MAX)]);
        let few = Watch { most: FEW, ..Watch::default() };
        assert!(few.looks_into(64) && !few.looks_into(65));
    }

    #[test]
    fn of_the_usual_life_nothing_is_said() {
        let [first, second, _] = times();
        let w = world(first);
        w.given_back(A);
        // (Lists on their way when it went may name it still.)
        w.traced(SCENE, second);
        w.scene(SCENE, [A, B].into_iter(), second);
        w.scene(SCENE, [B].into_iter(), second);
        frames(&w, FRAMES, |_| true);
        w.traced(SCENE, second);
        w.taken(A, A, 0x800);
        w.builds(A, second);
        assert_eq!(w.found(), 0, "{}", w.line());
        assert!(w.line().contains("3 there, 0 given back lately, 1 scenes, 0 findings"), "{}", w.line());
    }

    #[test]
    fn what_the_engine_deals_out_again_at_once_is_in_its_own_order() {
        let [first, second, third] = times();
        let w = world(first);
        w.dealt(0x7000, 0x100);
        w.builds(0x7000, first);
        w.scene(SCENE, [A, 0x7000].into_iter(), first);
        w.given_back(0x7000);
        w.dealt(0x7000, 0x80);
        // The scene from before has rays in front of what is built there next.
        w.traced(SCENE, second);
        w.builds(0x7000, second);
        w.scene(SCENE, [A, 0x7000].into_iter(), second);
        frames(&w, FRAMES, |_| true);
        w.traced(SCENE, third);
        assert_eq!(w.found(), 0, "{}", w.line());
    }

    #[test]
    fn memory_that_goes_while_a_list_may_run_is_said() {
        let [first, second, _] = times();
        let w = world(first);
        w.given_back(A);
        // The last scene that names it was begun later than the card has come.
        w.traced(SCENE, second);
        frames(&w, FRAMES - 1, |when| when < second);
        assert_eq!(w.found(), 0, "a frame too early");
        w.frame(|when| when < second);
        assert_eq!(w.found(), 1);
        // Once for each.
        frames(&w, 3, |when| when < second);
        assert_eq!(w.found(), 1);
    }

    #[test]
    fn a_scene_that_names_what_is_free_or_anothers_is_said() {
        let [first, second, third] = times();
        let w = world(first);
        w.given_back(A);
        frames(&w, FRAMES, |_| true);
        w.traced(SCENE, second);
        assert_eq!(w.found(), 1, "free");
        w.taken(A, A, 0x1000);
        w.traced(SCENE, third);
        assert_eq!(w.found(), 2, "another's");
        // A scene built anew names the one that is there now, and where one of geometry is built there is no scene any more.
        w.scene(SCENE, [A, B].into_iter(), third);
        w.traced(SCENE, third);
        w.given_back(B);
        frames(&w, FRAMES, |_| true);
        w.builds(SCENE, third);
        w.traced(SCENE, third + Duration::from_millis(1));
        assert_eq!(w.found(), 2);
    }

    /// Made smaller, one goes to another place under the same name, and the first is kept for scenes that name it.
    #[test]
    fn a_scene_that_names_a_place_somebody_has_left_is_said() {
        let [first, second, third] = times();
        let (w, name) = (Watch::default(), 0x100);
        w.taken(name, 0x20_0000, 0x1000);
        w.taken(SCENE, SCENE, 0x1000);
        w.scene(SCENE, [name].into_iter(), first);
        w.moved(name, 0x30_0000, 0x400);
        w.traced(SCENE, second);
        assert_eq!(w.found(), 0, "the first place is there");
        w.leaves(0x20_0000);
        w.traced(SCENE, third);
        assert_eq!(w.found(), 1);
        // Built anew it names the second.
        w.scene(SCENE, [name].into_iter(), third);
        w.traced(SCENE, third);
        assert_eq!(w.found(), 1);
    }

    #[test]
    fn memory_that_is_dealt_out_too_early_is_said() {
        let [first, ..] = times();
        let w = world(first);
        w.given_back(A);
        w.given_back(B);
        // (A frame off is no finding.)
        frames(&w, FRAMES - 1, |_| true);
        w.taken(A, A, 0x1000);
        assert_eq!(w.found(), 0);
        w.given_back(A);
        frames(&w, 2, |_| true);
        w.taken(A, A, 0x1000);
        assert_eq!(w.found(), 1);
    }

    #[test]
    fn memory_two_have_is_said() {
        let w = Watch::default();
        w.taken(A, A, 0x1000);
        w.taken(A + 0x800, A + 0x800, 0x100);
        assert_eq!(w.found(), 1);
        // One that goes by a name lies somewhere else.
        w.taken(0x100, 0x20_0000, 0x1000);
        w.moved(0x100, 0x30_0000, 0x400);
        w.taken(0x20_0000, 0x20_0000, 0x1000);
        assert_eq!(w.found(), 1);
        w.taken(0x30_0200, 0x30_0200, 0x100);
        assert_eq!(w.found(), 2);
    }
}
