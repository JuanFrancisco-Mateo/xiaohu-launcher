//! Which program each thread has in hand, for whoever wants to know that after a crash; and programs that need care since one: they come first, one at a
//! time and with nothing beside them, or are left out.
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::OnceLock;

/// Told before a thread begins with a program: the thread's number, the program's hash (0: it has none any more) and whether nothing else is converted.
pub type Tells = fn(usize, u64, bool);

static TELLS: OnceLock<Tells> = OnceLock::new();
static ALONE: OnceLock<BTreeSet<u64>> = OnceLock::new();
static WITHOUT: OnceLock<BTreeSet<u64>> = OnceLock::new();

thread_local! {
    static HERE: Cell<(usize, u64)> = const { Cell::new((0, 0)) };
}

/// Each once in a process, and before anything is made.
pub fn tell(tells: Tells) {
    let _ = TELLS.set(tells);
}

pub fn one_at_a_time(programs: BTreeSet<u64>) {
    let _ = ALONE.set(programs);
}

pub fn leave_out(programs: BTreeSet<u64>) {
    let _ = WITHOUT.set(programs);
}

/// This thread's number and the program it has in hand. (Asks for no memory: it is called where the process has crashed.)
pub fn here() -> (usize, u64) {
    HERE.get()
}

pub(crate) fn is_left_out(hash: u64) -> bool {
    WITHOUT.get().is_some_and(|programs| programs.contains(&hash))
}

pub(crate) fn is_alone(hash: u64) -> bool {
    ALONE.get().is_some_and(|programs| programs.contains(&hash))
}

/// This thread has that number from now on.
pub(crate) fn thread(number: usize) {
    HERE.set((number, 0));
}

pub(crate) fn takes(hash: u64, alone: bool) {
    let (thread, _) = HERE.get();
    HERE.set((thread, hash));
    if let Some(tells) = TELLS.get() {
        tells(thread, hash, alone);
    }
}
