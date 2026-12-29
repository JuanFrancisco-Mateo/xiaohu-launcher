//! Pipelines the driver's compiler crashes on (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! Such a crash ends the process that compiles, not one pipeline. So that process says in the memory it shares with whoever started it what each of its
//! threads has in hand ([`InHand`]): that memory is still there when the process is not, and costs no write to a disk. Started again, it first makes what
//! was in hand then, one at a time. What it crashes on alone, too, goes on a list on disk ([`Broken`]) and is made alone once more: a compiler that found no
//! memory crashes as well, and by the time anybody looks there is some again. What crashes twice alone is not compiled any more.
//!
//! The names on the list are those of [`super::compiled`]: another description or another code of a program is another pipeline. And the list is for one
//! card, driver and build of Direct3D, as what is kept is; with another one it begins anew.
use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use xiaohu_native_core::Awake;

use super::compiled::{HEAD, Name};

/// The list, in the folder of what is kept. (`apps/start`'s `native/prepare.rs` reads it, too.)
pub(super) const FILE: &str = "broken.txt";
const TITLE: &str = "pipelines this driver's compiler crashes on, for ";
/// Before the programs of one that is left out for now only ([`Broken::add_for_now`]).
const FOR_NOW: &str = "for now: ";
/// Before those of one that is left out for good. (`apps/start` looks for the same word.) 4.0.0 wrote nothing there, and had put some on the list for good
/// that crashed once alone, maybe for want of memory: a line with neither word is one for now, so each of them is tried once more.
const FOR_GOOD: &str = "for good: ";
/// So many of the list the log names one by one.
const TOLD: usize = 40;

// ---- The list ----------------------------------------------------------------------------------------------------------------------------

/// See the module.
pub(crate) struct Broken {
    path: PathBuf,
    /// The first line: for which card and driver the list is.
    title: String,
    /// By name, with the programs, for people.
    all: Mutex<HashMap<Name, String>>,
    /// Those left out for now are tried again: they count as if they were not on the list.
    tries: bool,
    /// What the driver compiles now, the one it began with first in front.
    now: Mutex<Vec<(Name, String, Awake)>>,
}

/// The driver compiles a pipeline for as long as this is there.
pub(super) struct Compiling<'a>(&'a Broken, Name);

impl Drop for Compiling<'_> {
    fn drop(&mut self) {
        let mut now = self.0.now();
        if let Some(at) = now.iter().position(|one| one.0 == self.1) {
            now.remove(at);
        }
    }
}

impl Broken {
    /// The list of a folder, for the card and driver `head` names ([`super::compiled::card`]). One that is for another is deleted.
    pub(super) fn open(folder: &Path, head: &[u8; HEAD]) -> Broken {
        let title = format!("{TITLE}{}", head.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
        let path = folder.join(FILE);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut lines = text.lines();
        let all = if lines.next() == Some(&title) {
            lines.filter_map(|line| line.split_once(' ')).filter_map(|(name, of)| Some((Name::from_str_radix(name, 16).ok()?, marked(of)))).collect()
        } else {
            let _ = std::fs::remove_file(&path);
            HashMap::new()
        };
        Broken { path, title, all: Mutex::new(all), tries: false, now: Mutex::default() }
    }

    fn all(&self) -> MutexGuard<'_, HashMap<Name, String>> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> MutexGuard<'_, Vec<(Name, String, Awake)>> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn compiling(&self, name: Name, of: &dyn Display) -> Compiling<'_> {
        self.now().push((name, of.to_string(), Awake::now()));
        Compiling(self, name)
    }

    /// What the driver has been at for the longest time, and how long.
    pub(super) fn longest(&self) -> Option<(Name, String, Duration)> {
        self.now().first().map(|(name, of, since)| (*name, of.clone(), since.elapsed()))
    }

    pub(super) fn has(&self, name: Name) -> bool {
        self.all().get(&name).is_some_and(|of| !(self.tries && of.starts_with(FOR_NOW)))
    }

    /// The pipeline is left out while the game begins again, and tried once more, alone, before the next play: it may not have been to blame.
    pub(super) fn add_for_now(&self, name: Name, of: &str) -> bool {
        self.put(name, format!("{FOR_NOW}{of}"))
    }

    /// The driver crashed on the pipeline when it was made alone. The first time it is left out for now, and is to be made alone once more; one that was
    /// left out for now already is left out for good. Whether it is.
    pub(super) fn crashed_alone(&self, name: Name, of: &str) -> bool {
        let is_again = self.all().get(&name).is_some_and(|of| of.starts_with(FOR_NOW));
        if is_again { self.add(name, of) } else { self.add_for_now(name, of) };
        is_again
    }

    /// For the process that compiles before play: those left out for now are to be made after all.
    pub(super) fn trying(mut self) -> Broken {
        self.tries = true;
        self
    }

    /// Those left out for now, with their programs.
    pub(super) fn for_now(&self) -> Vec<(Name, String)> {
        self.all().iter().filter_map(|(name, of)| Some((*name, of.strip_prefix(FOR_NOW)?.to_owned()))).collect()
    }

    /// One that was left out for now was made, or nobody knows it any more.
    pub(super) fn is_well(&self, name: Name) {
        let mut all = self.all();
        if all.get(&name).is_some_and(|of| of.starts_with(FOR_NOW)) {
            all.remove(&name);
            let _ = self.write(&all);
        }
    }

    /// The pipeline is on the list from now on, for good. Whether the next start knows that, too.
    pub(super) fn add(&self, name: Name, of: &str) -> bool {
        self.put(name, format!("{FOR_GOOD}{of}"))
    }

    /// (Written whole, beside the old one: there are few.)
    fn put(&self, name: Name, of: String) -> bool {
        let mut all = self.all();
        all.insert(name, of);
        let written = self.write(&all);
        if let Err(why) = &written {
            tracing::warn!("PC renderer: {}: {why}; the next start tries that pipeline again", self.path.display());
        }
        written.is_ok()
    }

    fn write(&self, all: &HashMap<Name, String>) -> std::io::Result<()> {
        let text = sorted(all).into_iter().fold(format!("{}\n", self.title), |text, line| text + &line + "\n");
        let beside = self.path.with_extension("new");
        std::fs::write(&beside, text).and_then(|()| std::fs::rename(&beside, &self.path))
    }

    /// Names them in the log, if there are any.
    pub(super) fn say(&self) {
        let lines = sorted(&self.all());
        if lines.is_empty() {
            return;
        }
        tracing::warn!("PC renderer: {} pipelines this driver's compiler does not get through with are not compiled ({}); where the program has another form, that runs, and the others are left out:", lines.len(), self.path.display());
        lines.iter().take(TOLD).for_each(|line| tracing::warn!("PC renderer: not compiled: {line}"));
    }
}

/// What a line of the list says of a pipeline, with the word before it.
fn marked(of: &str) -> String {
    if of.starts_with(FOR_NOW) || of.starts_with(FOR_GOOD) { of.to_owned() } else { format!("{FOR_NOW}{of}") }
}

fn sorted(all: &HashMap<Name, String>) -> Vec<String> {
    let mut lines: Vec<String> = all.iter().map(|(name, of)| format!("{name:032x} {of}")).collect();
    lines.sort_unstable();
    lines
}

/// Whether the list of a folder has some that are to be tried again before the next play.
pub(super) fn tries_some(folder: &Path) -> bool {
    std::fs::read_to_string(folder.join(FILE)).is_ok_and(|text| text.lines().skip(1).any(|line| line.split_once(' ').is_some_and(|(_, of)| !of.starts_with(FOR_GOOD))))
}

// ---- What is in hand ---------------------------------------------------------------------------------------------------------------------

const SLOTS: usize = 128;
const NOTHING: u32 = 0;
/// A thread compiles it, beside others.
const AMONG: u32 = 1;
/// It was in hand when the process crashed: it has to be made alone.
const SUSPECT: u32 = 2;
/// It is made now, and nothing else.
const ALONE: u32 = 3;
/// The same, and the PC has no memory left, which is not its doing: a crash now says nothing of it.
const SHORT: u32 = 4;
/// It ended the process so. The rest of this round goes on without it, and the next start tries it again.
const ASIDE: u32 = 5;

#[repr(C)]
struct Slot {
    state: AtomicU32,
    len: AtomicU32,
    name: [AtomicU64; 2],
    text: [AtomicU8; 96],
}

impl Slot {
    fn name(&self) -> Name {
        let [low, high] = [0, 1].map(|i| Name::from(self.name[i].load(Relaxed)));
        high << 64 | low
    }

    fn text(&self) -> String {
        let bytes: Vec<u8> = self.text.iter().take(self.len.load(Relaxed) as usize).map(|b| b.load(Relaxed)).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// The pipelines in hand, in shared memory. (Noughts at first: none.)
#[repr(C)]
pub(super) struct InHand([Slot; SLOTS]);

impl InHand {
    /// A thread begins with a pipeline, called `of`. Its place, for [`Self::ends`]; none is left where more threads are at it than there are places.
    pub(super) fn begins(&self, name: Name, of: &dyn Display) -> Option<usize> {
        // (Whoever crashes while it is only half written has not begun with it.)
        const WRITTEN: u32 = u32::MAX;
        let at = self.0.iter().position(|slot| slot.state.compare_exchange(NOTHING, WRITTEN, Acquire, Relaxed).is_ok())?;
        let slot = &self.0[at];
        [name as u64, (name >> 64) as u64].into_iter().zip(&slot.name).for_each(|(half, to)| to.store(half, Relaxed));
        let text = of.to_string();
        let len = text.bytes().zip(&slot.text).map(|(byte, to)| to.store(byte, Relaxed)).count();
        slot.len.store(len as u32, Relaxed);
        slot.state.store(AMONG, Release);
        Some(at)
    }

    /// The thread is through with what it has at `place`, if it has something, and goes on with this: another form of the same pipeline, say.
    pub(super) fn goes_on(&self, place: Option<usize>, name: Name, of: &dyn Display) -> Option<usize> {
        place.into_iter().for_each(|at| self.ends(at));
        self.begins(name, of)
    }

    /// A suspect is made now, alone.
    pub(super) fn alone(&self, at: usize) {
        self.0[at].state.store(ALONE, Release);
    }

    /// Whether what is made alone now would be to blame if the process ended at this moment. (Said again and again while it is made.)
    pub(super) fn blames(&self, it: bool) {
        let (from, to) = if it { (SHORT, ALONE) } else { (ALONE, SHORT) };
        for slot in &self.0 {
            let _ = slot.state.compare_exchange(from, to, Release, Relaxed);
        }
    }

    /// Those that would be left aside if the process ended now, with their programs.
    pub(super) fn not_blamed(&self) -> Vec<(Name, String)> {
        self.0.iter().filter(|slot| slot.state.load(Acquire) == SHORT).map(|slot| (slot.name(), slot.text())).collect()
    }

    /// This round goes on without a suspect: there is no memory to try it with.
    pub(super) fn put_aside(&self, at: usize) {
        self.0[at].state.store(ASIDE, Release);
    }

    /// Those this round goes on without.
    pub(super) fn aside(&self) -> HashSet<Name> {
        self.0.iter().filter(|slot| slot.state.load(Acquire) == ASIDE).map(Slot::name).collect()
    }

    pub(super) fn ends(&self, at: usize) {
        self.0[at].state.store(NOTHING, Release);
    }

    /// For a process that begins: what the one before it had in hand when it crashed. First what it crashed on alone (`found` gets that before it is
    /// forgotten here), then the suspects, with their places.
    pub(super) fn left(&self, found: &mut dyn FnMut(Name, &str)) -> HashMap<Name, usize> {
        let mut suspects = HashMap::new();
        for (at, slot) in self.0.iter().enumerate() {
            match slot.state.load(Acquire) {
                NOTHING | ASIDE => {}
                SHORT => slot.state.store(ASIDE, Release),
                ALONE => {
                    found(slot.name(), &slot.text());
                    self.ends(at);
                }
                AMONG | SUSPECT => {
                    slot.state.store(SUSPECT, Release);
                    if let Some(twice) = suspects.insert(slot.name(), at) {
                        self.ends(twice);
                    }
                }
                _ => self.ends(at),
            }
        }
        suspects
    }

    pub(super) fn called(&self, at: usize) -> String {
        self.0[at].text()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::render::compiled::tests::folder;

    /// Programs' hashes with a comma between them: a process with this crashes when it makes a pipeline of one. Behind one with `?` it does so only as
    /// long as the file [`ONCE`] names is not there, which it makes. Of one with `!` it takes memory instead, until somebody ends it.
    pub(in crate::render) const CRASHES: &str = "XIAOHU_NATIVE_TEST_CRASHES";
    pub(in crate::render) const ONCE: &str = "XIAOHU_NATIVE_TEST_CRASHED";
    /// So many bytes it takes at a time, ten times a second for four seconds.
    pub(in crate::render) const TAKEN: usize = 256 << 20;

    /// Does as a driver whose compiler crashes on a pipeline called `of`.
    pub(in crate::render) fn crash_on_purpose(of: &dyn Display) {
        use windows::Win32::System::Diagnostics::Debug::{SEM_NOGPFAULTERRORBOX, SetErrorMode};
        let Ok(all) = std::env::var(CRASHES) else { return };
        let of = of.to_string();
        if all.split(',').any(|hash| hash.strip_suffix('!').is_some_and(|hash| of.contains(hash))) {
            // (Asked for and not touched.)
            let mut taken = Vec::new();
            for _ in 0..40 {
                taken.push(std::hint::black_box(Vec::<u8>::with_capacity(TAKEN)));
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            return;
        }
        let first = || std::fs::File::create_new(std::env::var(ONCE).expect("a file")).is_ok();
        let crashes = all.split(',').any(|hash| of.contains(hash.trim_end_matches('?')) && (!hash.ends_with('?') || first()));
        if crashes {
            // (So that the others have begun with something, too.)
            std::thread::sleep(std::time::Duration::from_millis(100));
            // SAFETY: none: this is to crash as a driver does. (Without Windows' own report of it.)
            unsafe {
                SetErrorMode(SEM_NOGPFAULTERRORBOX);
                std::ptr::without_provenance_mut::<u32>(8).write_volatile(1);
            }
        }
    }

    #[test]
    fn what_the_driver_is_at_for_longest_is_known() {
        let at = folder("compiling");
        let list = Broken::open(&at, &[1; HEAD]);
        assert!(list.longest().is_none());
        let first = list.compiling(5, &"compute 5");
        std::thread::sleep(Duration::from_millis(60));
        let second = list.compiling(6, &"compute 6");
        let (name, of, since) = list.longest().unwrap();
        assert!((name, &*of) == (5, "compute 5") && since >= Duration::from_millis(20));
        drop(first);
        assert!(list.longest().is_some_and(|(name, _, since)| name == 6 && since < Duration::from_secs(5)));
        drop(second);
        assert!(list.longest().is_none());
        // Where nothing can be written, the next start would not know.
        assert!(!list.add(5, "compute 5"));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn the_list_is_for_one_card_and_driver() {
        let at = folder("broken");
        std::fs::create_dir_all(&at).unwrap();
        let open = |driver| Broken::open(&at, &[driver; HEAD]);
        let list = open(1);
        assert!(!list.has(5) && !at.join(FILE).exists());
        list.add(5, "compute 0000000000000007");
        list.add(Name::MAX, "mesh 0000000000000001 with pixel 0000000000000002");
        assert!(list.has(5) && list.has(Name::MAX) && !list.has(6));
        let list = open(1);
        assert_eq!(sorted(&list.all()), [
            "00000000000000000000000000000005 for good: compute 0000000000000007",
            "ffffffffffffffffffffffffffffffff for good: mesh 0000000000000001 with pixel 0000000000000002",
        ]);
        // Another driver: everything is tried again, and the old list does not come back.
        assert!(!open(2).has(5) && !open(1).has(5));
        std::fs::write(at.join(FILE), "something else\n00000000000000000000000000000005 x\n").unwrap();
        assert!(!open(1).has(5));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn what_is_left_out_for_now_is_tried_before_the_next_play() {
        let at = folder("for-now");
        std::fs::create_dir_all(&at).unwrap();
        let open = || Broken::open(&at, &[1; HEAD]);
        let list = open();
        assert!(!tries_some(&at) && list.add_for_now(5, "compute 5") && list.add(6, "compute 6"));
        assert!(open().has(5) && open().has(6) && tries_some(&at));
        let trying = open().trying();
        assert!(!trying.has(5) && trying.has(6));
        assert_eq!(trying.for_now(), [(5, "compute 5".to_owned())]);
        // It goes well; the other one is not asked about.
        trying.is_well(5);
        trying.is_well(6);
        assert!(!open().has(5) && open().has(6) && !tries_some(&at));
        // It is the one, after all.
        let trying = open().trying();
        assert!(trying.add_for_now(7, "compute 7") && trying.add(7, "compute 7"));
        assert!(trying.has(7) && open().has(7) && !tries_some(&at));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn only_what_crashes_twice_alone_is_left_out_for_good() {
        let at = folder("twice");
        std::fs::create_dir_all(&at).unwrap();
        let open = || Broken::open(&at, &[1; HEAD]);
        assert!(!open().crashed_alone(5, "compute 5") && tries_some(&at) && open().has(5) && !open().trying().has(5));
        // It went well, and crashes much later: that is a first time again.
        open().trying().is_well(5);
        assert!(!open().has(5) && !open().crashed_alone(5, "compute 5"));
        assert!(open().crashed_alone(5, "compute 5") && !tries_some(&at) && open().trying().has(5));
        // One the PC's memory ran out over has had its first time.
        assert!(open().add_for_now(6, "compute 6") && open().crashed_alone(6, "compute 6") && !tries_some(&at));
        let _ = std::fs::remove_dir_all(&at);
    }

    /// 4.0.0 left them out for good after one crash alone, on a PC with little memory some that nothing is wrong with.
    #[test]
    fn a_list_of_the_version_before_is_tried_once_more() {
        let at = folder("before");
        std::fs::create_dir_all(&at).unwrap();
        let open = || Broken::open(&at, &[1; HEAD]);
        assert!(open().add(5, "compute 5") && open().add(6, "compute 6"));
        let before = std::fs::read_to_string(at.join(FILE)).unwrap().replace(FOR_GOOD, "");
        assert!(before.ends_with("5 compute 5\n00000000000000000000000000000006 compute 6\n"), "{before}");
        std::fs::write(at.join(FILE), &before).unwrap();
        // Until then they stay out of play.
        assert!(tries_some(&at) && open().has(5) && open().has(6));
        let trying = open().trying();
        assert!(!trying.has(5) && !trying.has(6) && trying.for_now().len() == 2);
        trying.is_well(5);
        assert!(trying.crashed_alone(6, "compute 6"));
        assert!(!tries_some(&at) && !open().has(5) && open().trying().has(6));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn what_was_in_hand_is_made_alone_and_what_crashes_then_is_found() {
        // SAFETY: atomics, for which noughts will do.
        let hand: Box<InHand> = unsafe { Box::new(std::mem::zeroed()) };
        let left = |found: &mut Vec<(Name, String)>| hand.left(&mut |name, of| found.push((name, of.to_owned())));
        let mut found = Vec::new();
        assert!(left(&mut found).is_empty());
        let big = Name::MAX - 5;
        let places = [(1, "one"), (big, "two"), (3, "three")].map(|(name, of)| hand.begins(name, &of).unwrap());
        hand.ends(places[0]);
        // It crashed with two in hand.
        let suspects = left(&mut found);
        assert_eq!((suspects.len(), suspects[&big], suspects[&3], hand.called(places[1])), (2, places[1], places[2], "two".into()));
        // The first goes well, the other crashes again.
        hand.alone(places[1]);
        hand.ends(places[1]);
        hand.alone(places[2]);
        assert!(found.is_empty() && left(&mut found).is_empty());
        assert_eq!(found, [(3, "three".to_owned())]);
        assert!(left(&mut found).is_empty() && found.len() == 1);
        // It crashes before it comes to a suspect: that stays one.
        hand.begins(9, &"x".repeat(200)).unwrap();
        assert_eq!((left(&mut found).len(), left(&mut found).len(), hand.called(0)), (1, 1, "x".repeat(96)));
        // The PC had no memory left when the process ended over one that was made alone: it is no suspect any more, nobody blames it, and it stays aside.
        hand.ends(0);
        let at = hand.begins(11, &"eleven").unwrap();
        hand.alone(at);
        hand.blames(false);
        assert!(left(&mut found).is_empty() && found.len() == 1 && hand.aside() == HashSet::from([11]));
        assert!(left(&mut found).is_empty() && found.len() == 1 && hand.aside().len() == 1);
        hand.ends(at);
        // One that is not tried at all.
        let at = hand.begins(13, &"thirteen").unwrap();
        hand.put_aside(at);
        assert!(hand.not_blamed().is_empty() && left(&mut found).is_empty() && found.len() == 1 && hand.aside() == HashSet::from([13]));
        hand.ends(at);
        // The process after it sees that there is none, though the one that ended had not: nobody blames it either.
        let at = hand.begins(14, &"fourteen").unwrap();
        hand.alone(at);
        hand.blames(false);
        assert_eq!(hand.not_blamed(), [(14, "fourteen".to_owned())]);
        assert!(left(&mut found).is_empty() && found.len() == 1 && hand.aside() == HashSet::from([14]));
        hand.ends(at);
        // It had enough again before the crash.
        let at = hand.begins(12, &"twelve").unwrap();
        hand.alone(at);
        hand.blames(false);
        hand.blames(true);
        assert!(left(&mut found).is_empty() && found.pop().unwrap().0 == 12 && hand.aside().is_empty());
        // Another form after the first, again and again: one place at a time, and what it crashes on is the last.
        let mut place = None;
        (0..3 * SLOTS).for_each(|n| place = hand.goes_on(place, 100 + n as Name, &"a form"));
        hand.alone(place.unwrap());
        assert!(left(&mut found).is_empty() && found.pop().unwrap().0 == 99 + 3 * SLOTS as Name && found.len() == 1);
        hand.begins(9, &"nine").unwrap();
        // More threads than places.
        (1..SLOTS).for_each(|n| assert!(hand.begins(n as Name, &"").is_some()));
        assert!(hand.begins(500, &"").is_none());
    }
}
