//! The threads that decode.
//!
//! The engine's mixer must never wait for a decoder, so the decoding happens on two or three threads of our own, at the priority of the mixer's
//! own thread: what they do is due within a few of its steps (5 ms each). They take orders from one list, the most urgent kind first: a block of
//! reverb is asked for in the very next step, a voice has some steps' worth of samples in hand, a stream tens of milliseconds.
//!
//! An order only says where to look. What there is to do is found there, under that place's own lock: an order too many does no harm, and no
//! voice ever waits for another one's decoding. The threads run as long as the program does.
//!
//! **With twelve usable processors or fewer** (`XIAOHU_NATIVE_SOUND_APART`, on by itself there and not on Wine; `0`: off, `1`: on anywhere): threads at that
//! priority take a processor from the game's own whenever they like, and four fifths of what they do are packets, which have the most time. So one thread stays
//! there for the blocks and the voices, and packets have the others, a step above the usual: below a long recording job the frame waits for. How long a packet was
//! on its way at the most is in the log.
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_TIME_CRITICAL};
use xiaohu_native_core::few;

use crate::{Sound, lock};

/// Where a thread is to look: the reverb stream, the voice, the Opus stream of that number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    Block(usize),
    Voice(usize),
    Packet(usize),
}

/// How soon somebody must look there.
#[derive(Clone, Copy, PartialEq)]
pub enum Haste {
    /// There is time until a thread comes by, or until there are enough orders to be worth waking one: that takes the engine's thread longer
    /// than all the rest of an order.
    Later,
    /// One thread must be awake.
    Soon,
    /// It is due in the mixer's next step: another thread, if one has nothing to do, for the one that is awake may be held up.
    Now,
}

#[derive(Default)]
struct Orders {
    blocks: VecDeque<usize>,
    voices: VecDeque<usize>,
    packets: VecDeque<usize>,
    /// How many threads are at work, and how many have nothing to do.
    awake: usize,
    resting: usize,
}

/// As many voices as may wait for each thread that is awake before another is woken.
const MANY: usize = 12;

impl Orders {
    fn next(&mut self) -> Option<Job> {
        let block = self.blocks.pop_front().map(Job::Block);
        block.or_else(|| self.voices.pop_front().map(Job::Voice)).or_else(|| self.packets.pop_front().map(Job::Packet))
    }
}

pub struct Crew {
    orders: Mutex<Orders>,
    more: Condvar,
    begun: AtomicBool,
}

impl Crew {
    pub fn new() -> Crew {
        // Every place has one order in the list at most, so the lists never grow.
        let room = || VecDeque::with_capacity(crate::xma::VOICES);
        let orders = Orders { blocks: room(), voices: room(), packets: room(), awake: 0, resting: 0 };
        Crew { orders: Mutex::new(orders), more: Condvar::new(), begun: AtomicBool::new(false) }
    }

    /// Leaves an order.
    pub fn send(&self, job: Job, haste: Haste) {
        let mut orders = lock(&self.orders);
        match job {
            Job::Block(at) => orders.blocks.push_back(at),
            Job::Voice(at) => orders.voices.push_back(at),
            Job::Packet(at) => orders.packets.push_back(at),
        }
        self.wake(orders, haste);
    }

    /// An order that was left before can wait no longer.
    pub fn hurry(&self) {
        self.wake(lock(&self.orders), Haste::Soon);
    }

    fn wake(&self, orders: MutexGuard<Orders>, haste: Haste) {
        let waiting = orders.blocks.len() + orders.voices.len() + orders.packets.len();
        let due = haste == Haste::Now || haste == Haste::Soon && orders.awake == 0;
        let wake = orders.resting > 0 && (due || waiting > MANY * orders.awake.max(1));
        drop(orders);
        if wake {
            self.more.notify_one();
        }
    }

    fn wait(&self) -> Job {
        let mut orders = lock(&self.orders);
        loop {
            if let Some(job) = orders.next() {
                return job;
            }
            (orders.awake, orders.resting) = (orders.awake - 1, orders.resting + 1);
            orders = self.more.wait(orders).unwrap_or_else(PoisonError::into_inner);
            (orders.awake, orders.resting) = (orders.awake + 1, orders.resting - 1);
        }
    }

    /// The next order, if there is one: for the tests, which do the threads' work themselves.
    #[cfg(test)]
    pub fn take(&self) -> Option<Job> {
        lock(&self.orders).next()
    }
}

const APART: &str = "XIAOHU_NATIVE_SOUND_APART";

/// Whether Opus packets are decoded on threads of their own at a lower priority: on by itself with twelve usable processors or fewer, not on Wine.
fn apart_here() -> bool {
    few::on_twelve_or_fewer(APART)
}

/// How many threads decode where the game may use so many processors.
fn threads_with(processors: usize) -> usize {
    if processors >= 8 { 3 } else { 2 }
}

/// Begins `count` threads with `begin(number, for packets alone)`, which says whether one began: how many there are for everything, and for packets alone. The
/// first is for everything, and there are some for packets alone only beside it: what is no packet must have somebody, whatever fails.
fn begun(count: usize, apart: bool, mut begin: impl FnMut(usize, bool) -> bool) -> (usize, usize) {
    let first = begin(1, false);
    let apart = apart && first;
    let more = (2..=count).filter(|&n| begin(n, apart)).count();
    if apart { (1, more) } else { (usize::from(first) + more, 0) }
}

impl Sound {
    /// Begins the threads, the first time it is called.
    pub fn begin(&'static self) {
        if self.crew.begun.swap(true, Relaxed) {
            return;
        }
        self.begin_with(threads_with(xiaohu_native_core::processors::usable()), apart_here());
    }

    /// `apart`: all but one of the threads are for packets alone.
    fn begin_with(&'static self, count: usize, apart: bool) {
        let begin = |n: usize, packets: bool| {
            let begun = std::thread::Builder::new().name(format!("xiaohu-native sound {n}")).spawn(move || self.run(packets));
            if let Err(e) = &begun {
                tracing::error!("sound: thread {n} of {count} did not begin: {e}");
            }
            begun.is_ok()
        };
        let (of_all, of_packets) = begun(count, apart, begin);
        self.apart.store(of_packets > 0, Release);
        if of_packets > 0 {
            tracing::info!("sound: a thread decodes at the mixer's priority, {of_packets} for packets a step above the usual ({APART}=0: not)");
        } else {
            tracing::info!("sound: {of_all} threads decode, at the mixer's priority");
        }
    }

    /// Leaves an order for a stream's packet with those who decode them.
    pub fn send_packet(&self, at: usize) {
        let crew = if self.apart.load(Acquire) { &self.packets } else { &self.crew };
        crew.send(Job::Packet(at), Haste::Soon);
    }

    fn run(&self, packets: bool) {
        let (crew, priority) = if packets { (&self.packets, THREAD_PRIORITY_ABOVE_NORMAL) } else { (&self.crew, THREAD_PRIORITY_TIME_CRITICAL) };
        // SAFETY: the thread's own handle and a priority there is.
        if let Err(e) = unsafe { SetThreadPriority(GetCurrentThread(), priority) } {
            tracing::warn!("sound: a decoding thread keeps the usual priority: {e}");
        }
        lock(&crew.orders).awake += 1;
        loop {
            self.work(crew.wait());
        }
    }

    /// Does what there is to do where `job` says.
    pub fn work(&self, job: Job) {
        let done = catch_unwind(AssertUnwindSafe(|| match job {
            Job::Block(at) => self.compute_block(at),
            Job::Voice(at) => self.decode_voice(at),
            Job::Packet(at) => self.decode_packet(at),
        }));
        if done.is_err() {
            once!(error, "sound: {job:?} was given up after an error of ours");
            // The engine waits for an answer to these two; a voice is looked at again with its next update.
            match job {
                Job::Block(at) => self.give_up_block(at),
                Job::Packet(at) => self.give_up_packet(at),
                Job::Voice(_) => {}
            }
        }
    }
}

/// For the tests with real threads: whether `done` comes true within some seconds.
#[cfg(test)]
pub fn soon(mut done: impl FnMut() -> bool) -> bool {
    let begun = std::time::Instant::now();
    while !done() {
        if begun.elapsed().as_secs() >= 10 {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_held_to_few_processors_has_fewer_threads() {
        assert_eq!([1, 4, 7, 8, 32].map(threads_with), [2, 2, 2, 3, 3]);
        if std::env::var_os(APART).is_none() {
            assert_eq!(apart_here(), few::twelve_or_fewer());
        }
    }

    #[test]
    fn packets_go_to_those_who_are_for_them() {
        let sound = Sound::new(None);
        sound.send_packet(4);
        assert_eq!((sound.crew.take(), sound.packets.take()), (Some(Job::Packet(4)), None));
        sound.apart.store(true, Release);
        sound.send_packet(5);
        sound.crew.send(Job::Block(1), Haste::Now);
        assert_eq!((sound.crew.take(), sound.crew.take(), sound.packets.take()), (Some(Job::Block(1)), None, Some(Job::Packet(5))));
    }

    #[test]
    fn what_is_no_packet_always_has_a_thread() {
        // (Which of three fail, and whether they are to be apart: how many there are of both kinds, and for what each was begun.)
        let run = |fails: &[usize], apart: bool| {
            let mut asked = Vec::new();
            let there = begun(3, apart, |n, packets| {
                asked.push(packets);
                !fails.contains(&n)
            });
            (there, asked)
        };
        assert_eq!(run(&[], false), ((3, 0), vec![false; 3]));
        assert_eq!(run(&[], true), ((1, 2), vec![false, true, true]));
        assert_eq!(run(&[1], true), ((2, 0), vec![false; 3]));
        assert_eq!(run(&[3], true), ((1, 1), vec![false, true, true]));
        assert_eq!(run(&[2, 3], true), ((1, 0), vec![false, true, true]));
    }

    /// With threads of either kind every order is taken: none is left with those who are for something else.
    #[test]
    fn threads_apart_leave_no_order() {
        let sound: &'static Sound = Box::leak(Box::new(Sound::new(None)));
        sound.begin_with(3, true);
        assert!(sound.apart.load(Acquire));
        // (There is nothing to do at these places: a thread looks, and is through.)
        for at in 0..100 {
            sound.send_packet(at);
            sound.crew.send(Job::Block(at % 4), Haste::Now);
        }
        let through = |crew: &Crew, threads: usize| {
            let orders = lock(&crew.orders);
            orders.blocks.is_empty() && orders.packets.is_empty() && (orders.awake, orders.resting) == (0, threads)
        };
        assert!(soon(|| through(&sound.crew, 1) && through(&sound.packets, 2)));
    }

    #[test]
    fn the_most_urgent_kind_comes_first_and_each_kind_in_its_order() {
        let crew = Crew::new();
        for job in [Job::Packet(1), Job::Voice(7), Job::Block(3), Job::Voice(2), Job::Block(1), Job::Packet(0)] {
            crew.send(job, Haste::Soon);
        }
        let order: Vec<Job> = std::iter::from_fn(|| crew.take()).collect();
        assert_eq!(order, [Job::Block(3), Job::Block(1), Job::Voice(7), Job::Voice(2), Job::Packet(1), Job::Packet(0)]);
    }
}
