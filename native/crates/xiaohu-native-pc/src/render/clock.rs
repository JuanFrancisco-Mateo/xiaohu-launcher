//! The card's time of our lists, by what they do (`XIAOHU_NATIVE_PC_RENDER_TIMES`: 1 by programs of dispatches and by targets of draws, 2 by programs of
//! draws too, 3 by pass: engine render phase, target shape, and work kind).
//! `XIAOHU_NATIVE_PC_RENDER_TIMES_NAMED=<n>`: so many kinds are named.
//!
//! Without the variable a few frames in some minutes are looked at ([`EVERY`], [`LOOKED_AT`]), and the log has a line of each time: a player's frames that
//! take longer after an hour can be held against those before. A few are looked at as well once frames stay slow ([`SLOW`]): a PC with half a frame a
//! second never came to the next time. Between them there are no timestamps. (`XIAOHU_NATIVE_PC_RENDER_TIMES=0`: none at all.)
//! For a record of the run ([`super::record`]) more frames are looked at, more often, and draws by their programs ([`ForRecord`]).
//!
//! A list takes a timestamp of the card's wherever the kind of its work changes, and one at its end. When the card is through with it
//! ([`super::submit`] knows), the time between two of them is added to what the work was. Nothing waits for a timestamp. Work of two kinds that
//! overlaps on the card counts for the later one, and a queue's time holds whatever the other queue's work took from it.
//!
//! Behind each such line comes a second one that adds up all of it, the short ones too, by what it is for ([`super::purpose`]).
//!
//! `XIAOHU_NATIVE_PC_PARTS_CARD=1` (off), beside `XIAOHU_NATIVE_PC_PARTS` and the clock for all frames: the time is added up apart for every turn of the
//! parts ([`turn`]), and the log has a line of each turn, so that whoever reads them can hold the turns with a part against those without it, kind by kind.
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

use super::recorder::Open;
use crate::d3d::err;

/// Timestamps of a list at most: what comes behind the last but one counts for the kind before. (The longest lists change their kind of work 890 times.
/// With 512, the light and the reflections of such a list counted for whichever program was the 511th.)
const MARKS: usize = 2048;
/// Lists that have some, by their number.
const LISTS: usize = 2048;
/// So many programs are named for each purpose.
const EXAMPLES: usize = 4;
/// Kinds a report names, on the graphics queue and on the compute queue.
const NAMED: [usize; 2] = [36, 14];
/// Kinds a pass report (`XIAOHU_NATIVE_PC_RENDER_TIMES=3`) names by default.
const NAMED_PASS: [usize; 2] = [128, 48];

/// Without the variable: from so many frames so many are looked at, and the line comes so many later, when the card is through with them. (Lists are
/// recorded ahead of the frame that ends, so of the first and the last one only a part is: with more of them that matters less.)
const EVERY: u64 = 3600;
const LOOKED_AT: u64 = 8;
const LATER: u64 = 12;
/// So many frames in a row of at least this length are looked at too, and then none for that reason for so long. (One of a second or more counts for
/// four: nobody waits for twenty of those.)
const SLOW: Duration = Duration::from_millis(150);
const CRAWLS: Duration = Duration::from_secs(1);
const IN_A_ROW: u32 = 20;
const REST: Duration = Duration::from_secs(300);
/// The same three for that. (Room for the longest lists here too: 4 MiB with the lists' number.)
const MARKS_THEN: usize = 1024;
const LISTS_THEN: usize = 512;
const NAMED_THEN: [usize; 2] = [16, 6];
/// The same three for a record, and which frames it looks at: so many, first so long after the world was there, then as often as this. (A list that draws
/// the world changes its program some thousand times.)
const OF_RECORD: (usize, usize, [usize; 2]) = (4096, 512, [60, 30]);
const LOOKED_AT_FOR_RECORD: u64 = 32;
const FIRST_FOR_RECORD: Duration = Duration::from_secs(30);
const EVERY_FOR_RECORD: Duration = Duration::from_secs(120);

/// The end of a list: what goes back to its layout between lists.
pub(crate) const HOME: u64 = 1;
pub(crate) const COPIES: u64 = 2;
pub(crate) const CLEARS: u64 = 3;
pub(crate) const ASIDE: u64 = 4;
pub(crate) const STRUCTURES: u64 = 5;
pub(crate) const ROWS: u64 = 6;
/// With [`in_parts`]: structures of instances, new ones of geometry, those brought up to date, both of these at once, smaller copies.
pub(crate) const TOPS: u64 = 7;
pub(crate) const NEW_ONES: u64 = 8;
pub(crate) const MOVED_ONES: u64 = 9;
pub(crate) const NEW_AND_MOVED: u64 = 10;
pub(crate) const SMALLER: u64 = 11;

pub(crate) struct Clock {
    heap: ID3D12QueryHeap,
    answers: ID3D12Resource,
    /// The answers, for the processor.
    seen: usize,
    /// As [`MARKS`], [`LISTS`] and [`NAMED`].
    marks: usize,
    lists: usize,
    named: [usize; 2],
    /// Mode 3 (`XIAOHU_NATIVE_PC_RENDER_TIMES=3`): group by pass and show command counts.
    by_pass: bool,
    /// Ticks of a millisecond.
    rate: f64,
    sums: Mutex<Sums>,
    names: Mutex<HashMap<u64, String>>,
    /// With [`by_turn`]: the turn of the parts each list was begun in, plus one, by the list's number (0: in none that counts). Else there are none.
    turn_of: Box<[AtomicU32]>,
    /// And the sums of the turn that is under way, or over and not said yet.
    turn: Mutex<Turn>,
}

/// Since the last report.
#[derive(Default)]
struct Sums {
    frames: u64,
    queues: [Queue; 2],
    /// Ticks, stretches and calls of a kind, by queue.
    kinds: HashMap<(usize, u64), (u64, u64, u64)>,
    /// Lists beyond [`LISTS`].
    without: u64,
}

#[derive(Default, Clone, Copy)]
struct Queue {
    first: u64,
    last: u64,
    busy: u64,
    lists: u64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Sums {
    /// A list ran on `queue` behind those that were told of before; `at`: the card's answers for it, one more than it has marks.
    fn lands(&mut self, queue: usize, at: &[u64], marks: &[u64], calls: &[u32]) {
        for (i, &kind) in marks.iter().enumerate() {
            let k = self.kinds.entry((queue, kind)).or_default();
            k.0 += at[i + 1].saturating_sub(at[i]);
            k.1 += 1;
            k.2 += u64::from(calls.get(i).copied().unwrap_or(1));
        }
        let q = &mut self.queues[queue];
        let (from, to) = (at[0], at[marks.len()]);
        if q.lists == 0 {
            (q.first, q.last) = (from, from);
        }
        q.lists += 1;
        q.busy += to.saturating_sub(from.max(q.last));
        q.last = q.last.max(to);
    }
}

/// Longer is no frame but a menu, a film or a loading screen (as in `engine/parts.rs`).
const NO_FRAME: Duration = Duration::from_millis(250);

/// The card's time of one turn of the parts (`engine/parts.rs`), apart from all others.
#[derive(Default)]
struct Turn {
    /// Its number plus one; 0: there was none yet.
    stamp: u32,
    /// The parts that are on in it, as whoever has them take turns names them.
    on: String,
    /// The frames that were shown while its lists were begun, how long they took together, and how many of them were longer than a frame is.
    frames: u32,
    took: Duration,
    long: u32,
    sums: Sums,
    /// Lists of a turn before it that the card was through with only now: they are in no turn's sums.
    late: u64,
}

impl Turn {
    /// A frame was shown, `took` after the one before it. What was recorded until now was of the turn `before`, what is recorded from here on is of the turn
    /// `stamp` (both plus one; 0: of none, the parts settle). The turn that is over for good, when another begins here: the card is through with it by
    /// then, for the frames in which the new one settled lie between them.
    fn then(&mut self, before: u32, stamp: u32, took: Duration, on: impl FnOnce() -> String) -> Option<Turn> {
        if before != 0 && before == self.stamp {
            self.frames += 1;
            self.took += took;
            self.long += u32::from(took >= NO_FRAME);
        }
        if stamp == 0 || stamp == self.stamp {
            return None;
        }
        let over = std::mem::replace(self, Turn { stamp, on: on(), ..Turn::default() });
        (over.stamp != 0).then_some(over)
    }

    /// All of it in one line: sums of the whole turn, not per frame (who reads it divides by the frames). Behind each ` ## ` a kind of work: its queue,
    /// milliseconds, stretches, commands, and its name to the end. `rate`: ticks of a millisecond; `memory`: as [`super::card::memory`].
    fn said(&self, names: &HashMap<u64, String>, rate: f64, memory: Option<[u64; 3]>) -> String {
        let ms = |ticks: u64| ticks as f64 / rate;
        let mut text = format!(
            "the card's time in turn {} (on: {}): {} frames in {:.1} ms, {} long, {} lists too late;",
            self.stamp.saturating_sub(1),
            self.on,
            self.frames,
            self.took.as_secs_f64() * 1000.0,
            self.long,
            self.late,
        );
        if let Some([used, room, beside]) = memory {
            text.push_str(&format!(" {} of {} MiB on the card, {} beside it;", used >> 20, room >> 20, beside >> 20));
        }
        for (n, q) in self.sums.queues.iter().enumerate() {
            text.push_str(&format!(" {} {:.3} ms of {:.3} in {} lists;", ["graphics", "compute"][n], ms(q.busy), ms(q.last - q.first), q.lists));
        }
        let mut kinds: Vec<(usize, u64, u64, u64, u64)> = self.sums.kinds.iter().map(|((queue, kind), (ticks, stretches, calls))| (*queue, *ticks, *kind, *stretches, *calls)).collect();
        kinds.sort_by_key(|k| (k.0, std::cmp::Reverse(k.1), k.2));
        for (queue, ticks, kind, stretches, calls) in kinds {
            let name = names.get(&kind).map_or("?", |n| n.as_str());
            text.push_str(&format!(" ## {} {:.4} {stretches} {calls} {name}", ["g", "c"][queue], ms(ticks)));
        }
        text
    }
}

impl Clock {
    fn new(device: &ID3D12Device, (marks_of, lists, named): (usize, usize, [usize; 2]), by_pass: bool) -> Result<Clock, String> {
        let count = (marks_of * lists) as u32;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let desc = super::space::buffer_desc(u64::from(count) * 8, D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: plain creations; the descriptions live for the calls. The buffer stays mapped as long as it lives.
        unsafe {
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).map_err(err("a queue to ask"))?;
            let rate = queue.GetTimestampFrequency().map_err(err("the card's clock"))? as f64 / 1000.0;
            let mut marks: Option<ID3D12QueryHeap> = None;
            let of = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: count, NodeMask: 0 };
            device.CreateQueryHeap(&of, &mut marks).map_err(err("timestamps"))?;
            let mut answers: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut answers)
                .map_err(err("room for timestamps"))?;
            let (heap, answers) = (marks.ok_or("no timestamps")?, answers.ok_or("no room for timestamps")?);
            let mut seen = std::ptr::null_mut();
            answers.Map(0, None, Some(&mut seen)).map_err(err("timestamps for the processor"))?;
            let turn_of: Box<[AtomicU32]> = if by_turn() { (0..lists).map(|_| AtomicU32::new(0)).collect() } else { Box::default() };
            Ok(Clock { heap, answers, seen: seen as usize, marks: marks_of, lists, named, by_pass, rate, sums: Mutex::default(), names: Mutex::default(), turn_of, turn: Mutex::default() })
        }
    }

    /// What is recorded from here on is work of this kind; `name` says what that is, the first time.
    pub(crate) fn mark(&self, open: &mut Open, kind: u64, name: impl FnOnce() -> String) {
        if open.number >= self.lists {
            return;
        }
        if open.marks.last() == Some(&kind) || open.marks.len() >= self.marks - 1 {
            if let Some(last) = open.calls.last_mut() {
                *last = last.saturating_add(1);
            }
            return;
        }
        // SAFETY: a list that is open; a place of its own in the heap.
        unsafe { open.list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, (open.number * self.marks + open.marks.len()) as u32) };
        // (All of a list counts for the turn its first work was recorded in.)
        if open.marks.is_empty()
            && let Some(of) = self.turn_of.get(open.number)
        {
            of.store(TURN.load(Relaxed), Relaxed);
        }
        open.marks.push(kind);
        open.calls.push(1);
        let mut names = lock(&self.names);
        let name = names.entry(kind).or_insert_with(name);
        if named() {
            // SAFETY: a list that is open; the text is copied. Every kind but a list's first ends the one before it.
            unsafe {
                if open.marks.len() > 1 {
                    open.list.EndEvent();
                }
                let text = CString::new(name.as_str()).unwrap_or_default();
                let bytes = text.as_bytes_with_nul();
                open.list.BeginEvent(PLAIN_TEXT, Some(bytes.as_ptr().cast()), bytes.len() as u32);
            }
        }
    }

    /// The list is closed next.
    pub(crate) fn close(&self, open: &mut Open) {
        if open.marks.is_empty() {
            return;
        }
        let first = (open.number * self.marks) as u32;
        let count = open.marks.len() as u32;
        // SAFETY: as above; the answers have a place for each.
        unsafe {
            if named() {
                open.list.EndEvent();
            }
            open.list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, first + count);
            open.list.ResolveQueryData(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, first, count + 1, &self.answers, u64::from(first) * 8);
        }
    }

    /// The card is through with list `number`, which ran on `queue` behind those that were told of before.
    pub(crate) fn landed(&self, queue: usize, number: usize, marks: &[u64], calls: &[u32]) {
        let mut s = lock(&self.sums);
        if number >= self.lists || marks.is_empty() {
            s.without += 1;
            return;
        }
        // SAFETY: the answers of this list, which the card has written: its list is through, and is not used again before this call is.
        let at = unsafe { std::slice::from_raw_parts((self.seen as *const u64).add(number * self.marks), marks.len() + 1) };
        s.lands(queue, at, marks, calls);
        drop(s);
        let stamp = self.turn_of.get(number).map_or(0, |of| of.load(Relaxed));
        if stamp != 0 {
            let mut turn = lock(&self.turn);
            if turn.stamp == stamp {
                turn.sums.lands(queue, at, marks, calls);
            } else {
                turn.late += 1;
            }
        }
    }

    fn frame(&self) {
        lock(&self.sums).frames += 1;
    }

    /// What was looked at is over and done with: neither its sums nor its names (textures get other numbers) are for the next time.
    fn brief(&self) -> [String; 2] {
        super::crawl::took(self.worked());
        let lines = self.lines();
        lock(&self.names).clear();
        lines
    }

    /// How many milliseconds of a frame the card worked on the graphics queue, since the last report.
    fn worked(&self) -> f64 {
        let s = lock(&self.sums);
        s.queues[0].busy as f64 / self.rate / s.frames.max(1) as f64
    }

    /// The time since the last report, per frame: by kinds of work, the longest first; and by what they are for.
    pub(crate) fn lines(&self) -> [String; 2] {
        let s = std::mem::take(&mut *lock(&self.sums));
        let names = lock(&self.names);
        let frames = s.frames.max(1) as f64;
        let ms = |ticks: u64| ticks as f64 / self.rate / frames;
        let mut text = format!("the card's time per frame over {} frames ({} lists had no clock):", s.frames, s.without);
        for (n, q) in s.queues.iter().enumerate() {
            let mut kinds: Vec<(u64, u64, u64, u64)> = s.kinds.iter().filter(|((of, _), _)| *of == n).map(|((_, k), (t, s, c))| (*t, *s, *c, *k)).collect();
            kinds.sort_by_key(|k| std::cmp::Reverse(k.0));
            let shown = kinds.len().min(self.named[n]);
            text.push_str(&format!(
                " the {} queue worked {:.2} ms of {:.2} in {:.0} lists, {:.2} ms of it in {} kinds more than these:",
                ["graphics", "compute"][n],
                ms(q.busy),
                ms(q.last - q.first),
                q.lists as f64 / frames,
                ms(kinds[shown..].iter().map(|k| k.0).sum()),
                kinds.len() - shown,
            ));
            for (ticks, stretches, calls, kind) in &kinds[..shown] {
                let name = names.get(kind).map_or("?", |n| n.as_str());
                if self.by_pass {
                    text.push_str(&format!(" | {:.3} ms ({:.1}x, {:.0} cmds) {name}", ms(*ticks), *stretches as f64 / frames, *calls as f64 / frames));
                } else {
                    text.push_str(&format!(" | {:.3} ms ({:.1}x) {name}", ms(*ticks), *stretches as f64 / frames));
                }
            }
            text.push(';');
        }
        [text, by_purpose(&s, &names, ms)]
    }
}

/// All of it by what it is for, each with its longest programs. `ms`: of some ticks, per frame.
fn by_purpose(s: &Sums, names: &HashMap<u64, String>, ms: impl Fn(u64) -> f64) -> String {
    fn longest<K>(of: impl IntoIterator<Item = (K, u64)>) -> Vec<(K, u64)> {
        let mut all: Vec<_> = of.into_iter().collect();
        all.sort_by_key(|(_, ticks)| std::cmp::Reverse(*ticks));
        all
    }
    let mut text = String::from("what the card's time per frame went to:");
    for (n, queue) in ["graphics", "compute"].iter().enumerate() {
        let mut all: HashMap<&str, HashMap<&str, u64>> = HashMap::new();
        for ((_, kind), (ticks, _, _)) in s.kinds.iter().filter(|((of, _), _)| *of == n) {
            let (what, which) = super::purpose::of_work(names.get(kind).map_or("?", |n| n.as_str()));
            *all.entry(what).or_default().entry(which).or_default() += ticks;
        }
        if all.is_empty() {
            continue;
        }
        text.push_str(&format!(" on the {queue} queue"));
        for ((what, of), ticks) in longest(all.into_iter().map(|(what, of)| { let ticks = of.values().sum::<u64>(); ((what, of), ticks) })) {
            let of = longest(of);
            let named: Vec<String> = of.iter().take(EXAMPLES).map(|(which, ticks)| format!("{which} {:.2}", ms(*ticks))).collect();
            let more = if of.len() > EXAMPLES { format!(", {} more", of.len() - EXAMPLES) } else { String::new() };
            text.push_str(&format!(" | {what} {:.2} ms ({}{more})", ms(ticks), named.join(", ")));
        }
        text.push(';');
    }
    text
}

// SAFETY: D3D12 objects are free-threaded; a list's place among the answers is its own.
unsafe impl Send for Clock {}
// SAFETY: as above.
unsafe impl Sync for Clock {}

static CLOCK: OnceLock<Option<Clock>> = OnceLock::new();
/// What is recorded now gets timestamps.
static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    static OWN: RefCell<Option<(Option<&'static Clock>, Open)>> = const { RefCell::new(None) };
}

/// Runs `f`, which records a list of our own into `open`: what it does counts by its parts ([`part`]).
pub(crate) fn parts(clock: Option<&'static Clock>, open: &mut Open, f: impl FnOnce()) {
    if clock.is_none() && !super::crash::ours() {
        return f();
    }
    let lent = Open { list: open.list.clone(), number: open.number, name: open.name, marks: std::mem::take(&mut open.marks), calls: std::mem::take(&mut open.calls), crumbs: std::mem::take(&mut open.crumbs) };
    /// (Also when `f` panics: what is recorded after that does not belong to this list.)
    struct Over;
    impl Drop for Over {
        fn drop(&mut self) {
            OWN.take();
        }
    }
    OWN.set(Some((clock, lent)));
    let _over = Over;
    f();
    (open.marks, open.calls, open.crumbs) = OWN.take().map_or_else(Default::default, |(_, lent)| (lent.marks, lent.calls, lent.crumbs));
}

/// What this thread records from here on into a list of our own is this part of it. (Anywhere else it says nothing.)
pub(crate) fn part(name: &'static str) {
    OWN.with_borrow_mut(|own| {
        if let Some((_, open)) = own
            && super::crash::ours()
        {
            let list = open.list.clone();
            super::crash::mark(open, &list, format!("our own: {name}"));
        }
        if let Some((Some(clock), open)) = own {
            let kind = name.bytes().fold(0xcbf2_9ce4_8422_2325, |sum: u64, b| (sum ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
            clock.mark(open, kind, || format!("our own: {name}"));
        }
    });
}

fn variable() -> Option<u32> {
    static WANTED: OnceLock<Option<u32>> = OnceLock::new();
    *WANTED.get_or_init(|| std::env::var("XIAOHU_NATIVE_PC_RENDER_TIMES").ok().and_then(|v| v.trim().parse().ok()))
}

/// 0: no clock is wanted for all frames.
pub(crate) fn wanted() -> u32 {
    variable().unwrap_or(0)
}

/// Whether draws are told apart by their programs, not by their targets alone.
pub(crate) fn by_program() -> bool {
    wanted() > 1 || variable().is_none() && super::record::on()
}

/// `XIAOHU_NATIVE_PC_RENDER_TIMES=3`: group draws and dispatches by pass (phase, target shape, sub-pass).
#[inline]
pub(crate) fn by_pass() -> bool {
    wanted() == 3
}

/// `XIAOHU_NATIVE_PC_RENDER_TIMES_PARTS=1` (off), beside `XIAOHU_NATIVE_PC_RENDER_TIMES` (1 to 3): copies are told apart by what goes where, and structures for rays by
/// what is done to them, in place of one line for each. For looking alone: it sets some timestamps more and changes nothing the card does.
#[inline]
pub(crate) fn in_parts() -> bool {
    static PARTS: OnceLock<bool> = OnceLock::new();
    wanted() > 0 && *PARTS.get_or_init(|| std::env::var("XIAOHU_NATIVE_PC_RENDER_TIMES_PARTS").is_ok_and(|v| v.trim() == "1"))
}

/// What a name of [`named`] is, in the words of Microsoft's PIX: text of one byte a letter.
const PLAIN_TEXT: u32 = 1;

/// `XIAOHU_NATIVE_PC_RENDER_NAMED=1` (off), beside `XIAOHU_NATIVE_PC_RENDER_TIMES` (1 to 3): every kind of work lies in a range with its name in the list, for a
/// trace by NVIDIA's Nsight Graphics or Microsoft's PIX. For looking alone.
#[inline]
fn named() -> bool {
    static NAMED: OnceLock<bool> = OnceLock::new();
    wanted() > 0 && *NAMED.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_RENDER_NAMED"))
}

/// `XIAOHU_NATIVE_PC_PARTS_CARD=1` (off), beside `XIAOHU_NATIVE_PC_RENDER_TIMES` (1 to 3) and `XIAOHU_NATIVE_PC_PARTS`: the card's time is added up apart
/// for every turn of the parts, and each turn has a line ([`turn`]). For measuring alone: it sets no timestamp more and changes nothing the card does.
pub(crate) fn by_turn() -> bool {
    static APART: OnceLock<bool> = OnceLock::new();
    wanted() > 0 && *APART.get_or_init(|| std::env::var("XIAOHU_NATIVE_PC_PARTS_CARD").is_ok_and(|v| v.trim() == "1"))
}

/// The turn of the parts that a list begun now counts for, plus one; 0: for none.
static TURN: AtomicU32 = AtomicU32::new(0);

/// With [`by_turn`]: a frame of the world's was shown, `took` after the one before it, and what is recorded from here on is of turn `now` of the parts
/// (none: of no turn, for the parts settle or change soon); `on` names the parts that are on in it. The line of the turn before, when a new one begins.
/// (One thread shows the frames. A list counts for the turn in which its first work was recorded, so whoever calls leaves out the frames before a change
/// as well: one that is open across it would be half of each.)
pub(crate) fn turn(now: Option<u32>, took: Duration, on: impl FnOnce() -> String) -> Option<String> {
    if !by_turn() {
        return None;
    }
    let clock = there()?;
    let stamp = now.map_or(0, |turn| turn.saturating_add(1));
    let over = {
        let mut turn = lock(&clock.turn);
        let before = TURN.swap(stamp, Relaxed);
        turn.then(before, stamp, took, on)?
    };
    Some(over.said(&lock(&clock.names), clock.rate, super::card::memory()))
}

/// Starts the clock, for all frames or for a few of them.
pub(crate) fn start(device: &ID3D12Device) {
    CLOCK.get_or_init(|| {
        let by_pass = wanted() == 3;
        let size = match variable() {
            None if super::record::on() => OF_RECORD,
            None => (MARKS_THEN, LISTS_THEN, NAMED_THEN),
            Some(0) => return None,
            Some(_) => {
                let named = std::env::var("XIAOHU_NATIVE_PC_RENDER_TIMES_NAMED").ok().and_then(|n| n.trim().parse().ok());
                let default = if by_pass { NAMED_PASS } else { NAMED };
                (MARKS, LISTS, named.map_or(default, |n| [n; 2]))
            }
        };
        let clock = Clock::new(device, size, by_pass).inspect_err(|why| tracing::warn!(why, "PC renderer: no clock of the card's")).ok()?;
        ON.store(wanted() > 0, Relaxed);
        Some(clock)
    });
}

/// The clock, if what is recorded now gets timestamps.
#[inline]
pub(crate) fn running() -> Option<&'static Clock> {
    if ON.load(Relaxed) { there() } else { None }
}

fn there() -> Option<&'static Clock> {
    CLOCK.get()?.as_ref()
}

/// The list is closed next. (The frames that are looked at may be over since it was begun.)
pub(crate) fn closes(open: &mut Open) {
    super::crash::closes(open);
    if !open.marks.is_empty()
        && let Some(clock) = there()
    {
        clock.close(open);
    }
}

/// See [`Clock::landed`].
#[inline]
pub(crate) fn landed(queue: usize, number: usize, marks: &[u64], calls: &[u32]) {
    if (!marks.is_empty() || wanted() > 0)
        && let Some(clock) = there()
    {
        clock.landed(queue, number, marks, calls);
    }
}

/// What happens at the end of a frame when only a few are looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    Nothing,
    Begins,
    /// It was one of them; `true`: the last.
    Seen(bool),
    Says,
}

/// Which frames are looked at.
struct Looks {
    frame: u64,
    /// The frame the look that is under way began with.
    from: Option<u64>,
    /// Slow frames in a row up to now.
    slow: u32,
    /// None is begun for slow frames until this is over.
    rest: Duration,
}

impl Looks {
    const NEW: Looks = Looks { frame: 0, from: None, slow: 0, rest: Duration::ZERO };

    /// A frame is over that took so long.
    fn then(&mut self, took: Duration) -> Then {
        let frame = self.frame;
        self.frame += 1;
        self.rest = self.rest.saturating_sub(took);
        self.slow = if took >= SLOW { self.slow.saturating_add(if took >= CRAWLS { 4 } else { 1 }) } else { 0 };
        if let Some(from) = self.from {
            return match frame - from {
                n if n <= LOOKED_AT => Then::Seen(n == LOOKED_AT),
                n if n < LOOKED_AT + LATER => Then::Nothing,
                _ => {
                    self.from = None;
                    Then::Says
                }
            };
        }
        let slow = self.slow >= IN_A_ROW && self.rest.is_zero();
        if slow {
            self.rest = REST;
        }
        // (None of the others in the first minutes: the game loads.)
        if slow || frame >= EVERY && frame.is_multiple_of(EVERY) {
            self.from = Some(frame);
            return Then::Begins;
        }
        Then::Nothing
    }
}

/// Which frames are looked at for a record.
struct ForRecord {
    frame: u64,
    from: Option<u64>,
    /// When the next look begins; none: the world is not there yet.
    next: Option<Instant>,
}

impl ForRecord {
    const NEW: ForRecord = ForRecord { frame: 0, from: None, next: None };

    /// A frame is over; `world`: the game's world was drawn by now.
    fn then(&mut self, now: Instant, world: bool) -> Then {
        let frame = self.frame;
        self.frame += 1;
        if let Some(from) = self.from {
            return match frame - from {
                n if n <= LOOKED_AT_FOR_RECORD => Then::Seen(n == LOOKED_AT_FOR_RECORD),
                n if n < LOOKED_AT_FOR_RECORD + LATER => Then::Nothing,
                _ => {
                    self.from = None;
                    Then::Says
                }
            };
        }
        if !world || now < *self.next.get_or_insert(now + FIRST_FOR_RECORD) {
            return Then::Nothing;
        }
        self.next = Some(now + EVERY_FOR_RECORD);
        self.from = Some(frame);
        Then::Begins
    }
}

/// A frame is over. Lines for the log, if frames were looked at and the card is through with them.
pub(crate) fn frame() -> Option<[String; 2]> {
    static LOOKS: Mutex<(Looks, Option<Instant>)> = Mutex::new((Looks::NEW, None));
    static OF_THE_RECORD: Mutex<ForRecord> = Mutex::new(ForRecord::NEW);
    let clock = there()?;
    if wanted() > 0 {
        clock.frame();
        return None;
    }
    let then = if super::record::on() {
        lock(&OF_THE_RECORD).then(Instant::now(), super::frames::world_drawn())
    } else {
        let (looks, before) = &mut *lock(&LOOKS);
        let now = Instant::now();
        looks.then(before.replace(now).map_or(Duration::ZERO, |before| now - before))
    };
    match then {
        Then::Nothing => {}
        Then::Begins => ON.store(true, Relaxed),
        Then::Seen(last) => {
            clock.frame();
            if last {
                ON.store(false, Relaxed);
            }
        }
        Then::Says => {
            let lines = clock.brief();
            if super::record::on() {
                super::record::line("times", super::record::said!("{} marks; {}", if super::crash::is_full() { "many" } else { "few" }, super::record::listed(&lines[0])));
            }
            return Some(lines);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::testgpu::Gpu;
    use super::*;
    use windows::core::Interface;

    /// Lists with work of two kinds: each has its time, the queue's is no more than from the first list's beginning to the last one's end, and a report
    /// begins anew.
    #[test]
    fn a_list_says_how_long_the_card_took_for_each_kind_of_work() {
        let Some(gpu) = Gpu::get() else { return };
        let clock = Clock::new(&gpu.device, (MARKS, LISTS, NAMED), false).expect("a clock");
        let bytes = 32 << 20;
        let made = |n: u8| super::super::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, [D3D12_RESOURCE_FLAG_NONE; 2][usize::from(n)]);
        let (from, to) = (made(0), made(1));
        for number in [3usize, 7] {
            let mut marks = Vec::new();
            let mut calls = Vec::new();
            gpu.run(|list| {
                let mut open = Open { list: list.cast().unwrap(), number, name: 0, marks: Vec::new(), calls: Vec::new(), crumbs: Vec::new() };
                clock.mark(&mut open, 11, || "a large copy".into());
                // SAFETY: buffers of this size; nobody else uses them.
                unsafe { open.list.CopyBufferRegion(&to, 0, &from, 0, bytes) };
                clock.mark(&mut open, 11, || unreachable!("it is the same kind"));
                clock.mark(&mut open, 12, || "a small one".into());
                // SAFETY: as above.
                unsafe { open.list.CopyBufferRegion(&to, 0, &from, 0, 256) };
                clock.close(&mut open);
                marks = open.marks;
                calls = open.calls;
            });
            assert_eq!(marks, [11, 12]);
            clock.landed(0, number, &marks, &calls);
        }
        clock.landed(1, LISTS, &[11], &[1]);
        (0..2).for_each(|_| clock.frame());
        {
            let s = lock(&clock.sums);
            let (large, small, q) = (s.kinds[&(0, 11)], s.kinds[&(0, 12)], s.queues[0]);
            assert_eq!((large.1, large.2, small.1, small.2, q.lists, s.without), (2, 4, 2, 2, 2, 1));
            assert!(large.0 > small.0, "{large:?} {small:?}");
            assert!(q.busy >= large.0 && q.busy <= q.last - q.first, "{} of {}", q.busy, q.last - q.first);
        }
        let [line, purposes] = clock.lines();
        assert!(line.contains("over 2 frames") && line.contains("a large copy") && line.contains("a small one"), "{line}");
        assert!(purposes.contains(" on the graphics queue | other ") && purposes.contains("(a large copy ") && !purposes.contains("compute"), "{purposes}");
        assert!(clock.lines()[0].contains("over 0 frames") && lock(&clock.sums).kinds.is_empty());
        assert!(!lock(&clock.names).is_empty());
        clock.brief();
        assert!(lock(&clock.names).is_empty());
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    /// Whatever has no line of its own is in it all the same.
    #[test]
    fn all_of_it_is_added_up_by_what_it_is_for() {
        let mut names = HashMap::from([(1, "cs=01 CS_FinalGather_0".to_owned()), (2, "cs=02 CS_IrradianceCache_Shade".to_owned()), (3, "our own: DLSS".to_owned())]);
        names.extend((10..16).map(|n| (n, format!("cs={n} CS_Bloom{n}"))));
        let mut s = Sums::default();
        s.kinds.extend([((0, 1), (500, 1, 1)), ((0, 2), (1500, 2, 2)), ((0, 3), (700, 1, 1)), ((1, 1), (40, 1, 1)), ((0, 99), (10, 1, 1))]);
        s.kinds.extend((10..16).map(|n| ((0, n), (n, 1, 1))));
        assert_eq!(by_purpose(&s, &names, |ticks| ticks as f64 / 100.0), concat!(
            "what the card's time per frame went to: on the graphics queue | light around 20.00 ms (CS_IrradianceCache_Shade 15.00, CS_FinalGather_0 5.00)",
            " | upscaler 7.00 ms (DLSS 7.00) | after the picture 0.75 ms (CS_Bloom15 0.15, CS_Bloom14 0.14, CS_Bloom13 0.13, CS_Bloom12 0.12, 2 more)",
            " | other 0.10 ms (? 0.10); on the compute queue | light around 0.40 ms (CS_FinalGather_0 0.40);"
        ));
        assert_eq!(by_purpose(&Sums::default(), &names, |_| 0.0), "what the card's time per frame went to:");
    }

    #[test]
    fn a_few_frames_are_looked_at_now_and_then_and_never_the_first() {
        let mut looks = Looks::NEW;
        let all: Vec<(u64, Then)> = (0..3 * EVERY).map(|n| (n, looks.then(Duration::from_millis(16)))).filter(|(_, t)| *t != Then::Nothing).collect();
        let one = |from: u64| {
            let seen = (1..=LOOKED_AT).map(move |n| (from + n, Then::Seen(n == LOOKED_AT)));
            std::iter::once((from, Then::Begins)).chain(seen).chain([(from + LOOKED_AT + LATER, Then::Says)])
        };
        assert_eq!(all, one(EVERY).chain(one(2 * EVERY)).collect::<Vec<_>>());
    }

    #[test]
    fn a_record_looks_at_frames_of_the_world_alone_and_again_after_a_while() {
        let (mut looks, began) = (ForRecord::NEW, Instant::now());
        let mut at = |second: u64, world: bool| looks.then(began + Duration::from_secs(second), world);
        assert!((0..100).all(|s| at(s, false) == Then::Nothing));
        assert!((100..130).all(|s| at(s, true) == Then::Nothing));
        assert_eq!(at(130, true), Then::Begins);
        let rest: Vec<Then> = (0..LOOKED_AT_FOR_RECORD + LATER).map(|_| at(131, true)).collect();
        assert_eq!(rest.iter().filter(|t| **t == Then::Seen(false)).count() as u64, LOOKED_AT_FOR_RECORD - 1);
        assert_eq!((rest[LOOKED_AT_FOR_RECORD as usize - 1], *rest.last().unwrap()), (Then::Seen(true), Then::Says));
        assert_eq!((at(249, true), at(250, true)), (Then::Nothing, Then::Begins));
    }

    #[test]
    fn frames_that_stay_slow_are_looked_at_too_and_not_again_at_once() {
        let mut looks = Looks::NEW;
        let mut begun = |ms: &[u64]| ms.iter().map(|&ms| looks.then(Duration::from_millis(ms))).filter(|t| *t == Then::Begins).count();
        // A few long ones among others say nothing, however long.
        assert_eq!(begun(&[16, 900, 900, 16, 900, 16].repeat(50)), 0);
        assert_eq!(begun(&[900; 19]), 0);
        assert_eq!(begun(&[900; 1]), 1);
        assert_eq!(begun(&[1500; 199]), 0);
        assert_eq!(begun(&[1500; 1]), 1);
        // Five of a second and more are enough.
        let mut looks = Looks::NEW;
        assert_eq!((0..5).map(|_| looks.then(Duration::from_millis(1900))).position(|t| t == Then::Begins), Some(4));
    }

    #[test]
    fn a_look_at_slow_frames_ends_as_the_others_do() {
        let mut looks = Looks::NEW;
        let of: Vec<Then> = (0..60).map(|_| looks.then(SLOW)).filter(|t| *t != Then::Nothing).collect();
        assert_eq!(of.len() as u64, LOOKED_AT + 2);
        assert_eq!((of[0], of[LOOKED_AT as usize], of[LOOKED_AT as usize + 1]), (Then::Begins, Then::Seen(true), Then::Says));
    }

    /// A list that was not begun with a mark, one with more kinds than there is room for, and one of a number beyond the room, for a few frames alone.
    #[test]
    fn the_small_clock_keeps_to_its_room() {
        let Some(gpu) = Gpu::get() else { return };
        let clock = Clock::new(&gpu.device, (4, 8, [1, 1]), false).expect("a clock");
        let mut all = Vec::new();
        for (number, kinds) in [(0usize, 0u64), (7, 9), (8, 2)] {
            gpu.run(|list| {
                let mut open = Open { list: list.cast().unwrap(), number, name: 0, marks: Vec::new(), calls: Vec::new(), crumbs: Vec::new() };
                (0..kinds).for_each(|kind| clock.mark(&mut open, kind, || format!("kind {kind}")));
                clock.close(&mut open);
                all.push((number, open.marks, open.calls));
            });
        }
        assert_eq!(all, [(0, vec![], vec![]), (7, vec![0, 1, 2], vec![1, 1, 7]), (8, vec![], vec![])]);
        all.iter().filter(|(_, marks, _)| !marks.is_empty()).for_each(|(number, marks, calls)| clock.landed(0, *number, marks, calls));
        clock.frame();
        let [line, _] = clock.brief();
        assert!(line.contains("in 2 kinds more than these") && line.contains("kind "), "{line}");
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    /// What the timestamps cost the card: 4000 small copies with one between any two, and without.
    #[test]
    #[ignore = "a measurement"]
    fn what_marks_cost() {
        let Some(gpu) = Gpu::get() else { return };
        let clock = Clock::new(&gpu.device, (8192, 4, NAMED), false).expect("a clock");
        let made = || super::super::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 1 << 20, D3D12_RESOURCE_FLAG_NONE);
        let (from, to) = (made(), made());
        let mut took = [Vec::new(), Vec::new()];
        for round in 0..40 {
            let with = round % 2;
            let mut marks = Vec::new();
            let mut calls = Vec::new();
            gpu.run(|list| {
                let mut open = Open { list: list.cast().unwrap(), number: with, name: 0, marks: Vec::new(), calls: Vec::new(), crumbs: Vec::new() };
                clock.mark(&mut open, 1000, String::new);
                for i in 0..4000u64 {
                    if with == 1 {
                        clock.mark(&mut open, i % 2, String::new);
                    }
                    // SAFETY: buffers of this size; nobody else uses them.
                    unsafe { open.list.CopyBufferRegion(&to, i % 1024 * 256, &from, i % 1024 * 256, 256) };
                }
                clock.close(&mut open);
                marks = open.marks;
                calls = open.calls;
            });
            clock.landed(with, with, &marks, &calls);
            let q = std::mem::take(&mut *lock(&clock.sums)).queues[with];
            took[with].push(q.busy as f64 / clock.rate);
        }
        took.iter_mut().for_each(|t| t.sort_by(f64::total_cmp));
        println!("4000 copies: {:.3} ms, with a timestamp before each {:.3} ms", took[0][10], took[1][10]);
    }

    #[test]
    fn a_list_as_long_as_the_longest_has_a_time_for_every_kind() {
        let Some(gpu) = Gpu::get() else { return };
        let clock = Clock::new(&gpu.device, (MARKS, 8, NAMED), false).expect("a clock");
        let mut marks = Vec::new();
        let mut calls = Vec::new();
        gpu.run(|list| {
            let mut open = Open { list: list.cast().unwrap(), number: 1, name: 0, marks: Vec::new(), calls: Vec::new(), crumbs: Vec::new() };
            (0..900).for_each(|kind| clock.mark(&mut open, kind, || "one of many".into()));
            clock.close(&mut open);
            marks = open.marks;
            calls = open.calls;
        });
        clock.landed(0, 1, &marks, &calls);
        assert_eq!((marks.len(), lock(&clock.sums).kinds.len()), (900, 900));
        assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
    }

    #[test]
    fn a_list_of_our_own_says_what_its_parts_are() {
        let Some(gpu) = Gpu::get() else { return };
        let clock: &'static Clock = Box::leak(Box::new(Clock::new(&gpu.device, (MARKS, 8, NAMED), false).expect("a clock")));
        let mut marks = Vec::new();
        gpu.run(|list| {
            let mut open = Open { list: list.cast().unwrap(), number: 5, name: 0, marks: Vec::new(), calls: Vec::new(), crumbs: Vec::new() };
            clock.mark(&mut open, ASIDE, || "lists of our own".into());
            parts(Some(clock), &mut open, || ["one", "another", "another"].into_iter().for_each(part));
            part("nobody's");
            parts(None, &mut open, || part("without a clock"));
            clock.close(&mut open);
            marks = open.marks;
        });
        let names = lock(&clock.names);
        assert_eq!(marks.iter().map(|m| names[m].as_str()).collect::<Vec<_>>(), ["lists of our own", "our own: one", "our own: another"]);
        assert_eq!(names.len(), 3);
        drop(names);
        assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
    }

    /// The turns of the parts: a frame counts for the turn it lay in, none while the parts settle, a list that lands in those frames is its turn's still, and
    /// a turn is said when the next one begins.
    #[test]
    fn a_turn_of_the_parts_has_sums_of_its_own() {
        let ms = Duration::from_millis;
        let mut t = Turn::default();
        assert!(t.then(0, 0, ms(16), String::new).is_none());
        assert!(t.then(0, 5, ms(16), || "a, b".into()).is_none(), "there was none before it");
        assert_eq!((t.stamp, t.frames, t.on.as_str()), (5, 0, "a, b"));
        // Three frames of it, one of them a menu. The last is told of when the next turn settles already, and the frames after that are nobody's.
        assert!(t.then(5, 5, ms(16), || unreachable!()).is_none());
        assert!(t.then(5, 5, ms(300), || unreachable!()).is_none());
        assert!(t.then(5, 0, ms(16), || unreachable!()).is_none());
        assert!(t.then(0, 0, ms(16), || unreachable!()).is_none());
        assert_eq!((t.frames, t.took, t.long), (3, ms(332), 1));
        t.sums.lands(0, &[100, 300, 350], &[7, 8], &[2, 1]);
        t.sums.lands(1, &[0, 40], &[7], &[1]);
        let over = t.then(0, 6, ms(16), || "c".into()).expect("turn 4 is over");
        assert_eq!((t.stamp, t.frames, t.on.as_str(), t.sums.kinds.len()), (6, 0, "c", 0));
        let names = HashMap::from([(7, "pass [lighting | cs | gi/probes]".to_owned()), (8, "our own: DLSS".to_owned())]);
        assert_eq!(over.said(&names, 100.0, Some([3 << 30, 8 << 30, 5 << 20])), concat!(
            "the card's time in turn 4 (on: a, b): 3 frames in 332.0 ms, 1 long, 0 lists too late; 3072 of 8192 MiB on the card, 5 beside it;",
            " graphics 2.500 ms of 2.500 in 1 lists; compute 0.400 ms of 0.400 in 1 lists;",
            " ## g 2.0000 1 2 pass [lighting | cs | gi/probes] ## g 0.5000 1 1 our own: DLSS ## c 0.4000 1 1 pass [lighting | cs | gi/probes]"
        ));
        // Without the card's memory, and with a kind nobody named.
        t.sums.lands(0, &[0, 10], &[9], &[1]);
        let next = t.then(6, 7, ms(20), String::new).expect("turn 5 is over");
        assert_eq!(
            next.said(&names, 100.0, None),
            "the card's time in turn 5 (on: c): 1 frames in 20.0 ms, 0 long, 0 lists too late; graphics 0.100 ms of 0.100 in 1 lists; compute 0.000 ms of 0.000 in 0 lists; ## g 0.1000 1 1 ?"
        );
    }

    /// Off without its word, and without the clock for all frames.
    #[test]
    fn the_turns_have_no_sums_of_their_own_by_themselves() {
        if ["XIAOHU_NATIVE_PC_PARTS_CARD", "XIAOHU_NATIVE_PC_RENDER_TIMES"].iter().all(|name| std::env::var_os(name).is_none()) {
            assert!(!by_turn());
            assert_eq!(turn(Some(3), Duration::from_millis(16), || unreachable!()), None);
        }
    }

    #[test]
    fn pass_labels_roll_up_into_purposes() {
        let names = HashMap::from([
            (1, "pass [g-buffer, opaque | 6RT+D 1704x960 | vehicles]".to_owned()),
            (2, "pass [cascade shadows 2 | 0RT+D 1024x1024 | shadows]".to_owned()),
            (3, "pass [lighting | cs | gi/probes]".to_owned()),
        ]);
        let mut s = Sums::default();
        s.kinds.extend([((0, 1), (420, 3, 180)), ((0, 2), (250, 1, 95)), ((0, 3), (900, 2, 42))]);
        let line = by_purpose(&s, &names, |ticks| ticks as f64 / 100.0);
        assert!(line.contains("light around 9.00 ms (lighting | cs | gi/probes 9.00)"), "{line}");
        assert!(line.contains("things 4.20 ms (g-buffer, opaque | 6RT+D 1704x960 | vehicles 4.20)"), "{line}");
        assert!(line.contains("shadows 2.50 ms (cascade shadows 2 | 0RT+D 1024x1024 | shadows 2.50)"), "{line}");
    }
}
