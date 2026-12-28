//! The checks of Classic's hold with the rule that is on there: the same numbers.
use super::*;

#[derive(Clone, Copy, Debug)]
enum What {
    Started,
    Sent(u64),
    Landed,
}

/// What one frame of the made-up title and card takes, in us.
#[derive(Clone, Copy)]
struct Load {
    card: u64,
    /// The card's time differs by up to this from frame to frame.
    jitter: u64,
    render: u64,
    /// Added to the tick.
    stall: u64,
    not_now: Option<Why>,
}

/// 44 frames a second, the card the limit.
const CARD: Load = Load {
    card: 22_900,
    jitter: 500,
    render: 12_000,
    stall: 0,
    not_now: None,
};
/// 59 frames a second, the title's render thread the limit.
const PROCESSOR: Load = Load {
    card: 12_000,
    render: 17_000,
    ..CARD
};

#[derive(Clone, Copy, Debug)]
struct Row {
    held: u64,
    depth: u64,
    /// From the tick to the frame's end at the card.
    delay: u64,
    interval: u64,
    stood: u64,
}

/// The title's three threads one behind the other, and a card that takes
/// `ahead` us of work before the submitting thread has to wait.
struct Queue {
    ahead: u64,
    /// A waiting tick is woken when the card is done with a frame ([`news`]).
    wakes: bool,
    /// Also deliver the wake from `sent` as soon as the card stood.
    wake_on_stand: bool,
    /// The title sends two fifths of a frame, then nothing until 5 ms before
    /// its end.
    pauses: bool,
    /// The target asked for, whatever the frames.
    asked: Option<u64>,
    hold: Hold,
    number: u64,
    tick_end: u64,
    rendered: u64,
    sent: u64,
    done: u64,
    seed: u64,
    to_come: Vec<(u64, u64, What)>,
    rows: Vec<Row>,
}

impl Queue {
    fn new() -> Self {
        let at = 1_000_000;
        Self {
            ahead: 20_000,
            wakes: true,
            wake_on_stand: false,
            pauses: false,
            asked: None,
            hold: Hold::new(),
            number: 0,
            tick_end: at,
            rendered: at,
            sent: at,
            done: at,
            seed: 7,
            to_come: Vec::new(),
            rows: Vec::new(),
        }
    }

    fn tell(&mut self, now: u64) {
        self.to_come.sort_by_key(|&(at, ..)| at);
        while self.to_come.first().is_some_and(|&(at, ..)| at <= now) {
            let (at, number, what) = self.to_come.remove(0);
            match what {
                What::Started => self.hold.started(number, at),
                What::Sent(stood) => {
                    self.hold.sent(number, at, stood);
                    if let Some(forecast) = &mut self.hold.forecast {
                        forecast.sent(number, at, 200);
                    }
                }
                What::Landed => self.hold.landed(number, at),
            }
        }
    }

    fn frame(&mut self, load: Load) {
        self.number += 1;
        let arrived = self.tick_end;
        let mut now = arrived;
        self.tell(now);
        let target = self
            .asked
            .unwrap_or_else(|| share(self.hold.period));
        self.hold
            .arrive(now, load.not_now.map_or(Ok(target), Err));
        while let Step::Until(at) = self.hold.step(now, self.number, arrived) {
            assert!(at > now, "a wait that ends in the past");
            let done = self.to_come.iter().filter_map(|&(done, _, what)| {
                let wake = matches!(what, What::Landed)
                    || (self.wake_on_stand && matches!(what, What::Sent(us) if us >= STOOD_US));
                (wake && now < done).then_some(done)
            });
            let news = done.min().filter(|_| self.wakes);
            now = news.map_or(at, |news| news.min(at));
            self.tell(now);
        }
        self.hold.ticked(self.number, now, arrived);
        self.seed = (self.seed * 1_103_515_245 + 12_345) & 0x7FFF_FFFF;
        let card = load.card - load.jitter + (self.seed >> 8) % (2 * load.jitter + 1);
        let flip = (now + 8_000 + load.stall).max(self.rendered);
        self.tick_end = flip + 1_000;
        self.rendered = (flip + load.render).max(self.sent);
        let started = (flip + 2_000).max(self.sent);
        self.sent = (self.rendered + 1_000).max((self.done + card).saturating_sub(self.ahead));
        let last = self.done;
        self.done = (last.max(started) + card).max(self.sent + 1_500);
        if self.pauses {
            let first = card * 42 / 100;
            let before = last.max(started + 2_500) + first;
            let rest = before.max(self.sent - 5_000) + card - first;
            self.done = rest.max(self.sent + 1_500);
        }
        let row = Row {
            held: now - arrived,
            depth: self.done - self.sent,
            delay: self.done - now,
            interval: self.done - last,
            stood: (self.done - last).saturating_sub(card),
        };
        self.to_come.extend([
            (started, self.number, What::Started),
            (self.sent, self.number, What::Sent(row.stood)),
            (self.done, self.number, What::Landed),
        ]);
        self.rows.push(row);
    }

    fn run(&mut self, frames: usize, load: Load) -> Vec<Row> {
        let from = self.rows.len();
        (0..frames).for_each(|_| self.frame(load));
        self.rows[from..].to_vec()
    }
}

fn mean(rows: &[Row], of: impl Fn(&Row) -> u64) -> u64 {
    rows.iter().map(of).sum::<u64>() / rows.len() as u64
}

fn most(rows: &[Row], of: impl Fn(&Row) -> u64) -> u64 {
    rows.iter().map(of).max().unwrap()
}

fn spread(rows: &[Row], of: impl Fn(&Row) -> u64) -> u64 {
    most(rows, &of) - rows.iter().map(&of).min().unwrap()
}

#[test]
fn a_steady_card_gets_a_steady_hold_and_never_stands() {
    for jitter in [0, 500] {
        let mut queue = Queue::new();
        let free = queue.run(24, Load { jitter, ..CARD });
        assert_eq!(most(&free, |r| r.held), 0, "nothing before it has learned");
        let ramp = queue.run(100, Load { jitter, ..CARD });
        assert!(
            ramp.iter().all(|r| r.stood == 0),
            "the frames come no later for it"
        );
        let steady = queue.run(400, Load { jitter, ..CARD });
        assert!(steady.iter().all(|r| r.held > 12_000 && r.stood < STOOD_US));
        assert!(spread(&steady, |r| r.held) <= 4 * jitter + 200);
        assert!(spread(&steady, |r| r.depth) <= 6 * jitter + 200);
        assert!(mean(&steady, |r| r.depth) < 14_000);
        assert!(mean(&steady, |r| r.delay) + 30_000 < mean(&free[8..], |r| r.delay));
        assert!(mean(&steady, |r| r.interval).abs_diff(CARD.card) < 100);
        assert_eq!(queue.hold.window.let_go, [0; WHYS]);
    }
}

#[test]
fn frames_that_wait_on_the_titles_side_are_drained_too() {
    // As in the traces of 25 Dec: the queue itself is no deeper than 8 to 14 ms.
    for ahead in [8_000, 11_000, 14_000] {
        for jitter in [0, 500, 1_500, 3_000] {
            for render in [9_000, 12_000, 16_000] {
                let load = Load {
                    jitter,
                    render,
                    ..CARD
                };
                let mut queue = Queue::new();
                queue.ahead = ahead;
                let free = queue.run(24, load);
                queue.run(276, load);
                let steady = queue.run(500, load);
                let before = mean(&free[8..], |r| r.delay);
                assert!(mean(&steady, |r| r.delay) + 35_000 < before);
                assert!(mean(&steady, |r| r.stood) < 50, "{ahead} {jitter} {render}");
                assert_eq!(queue.hold.window.let_go, [0; WHYS]);
            }
        }
    }
}

#[test]
fn a_processor_at_its_limit_never_gets_a_hold() {
    let mut queue = Queue::new();
    let rows = queue.run(900, PROCESSOR);
    assert_eq!(most(&rows, |r| r.held), 0);
    assert_eq!(queue.hold.window.held, 0);
}

#[test]
fn a_hitch_of_100_ms_is_let_go_at_once_and_the_hold_comes_back() {
    for hitch in [
        Load {
            stall: 100_000,
            ..CARD
        },
        Load {
            card: 122_900,
            ..CARD
        },
    ] {
        let mut queue = Queue::new();
        let before = queue.run(300, CARD);
        queue.frame(hitch);
        let after = queue.run(100, CARD);
        // The ticks begun before anybody could know, then none.
        assert_eq!(most(&after[2..20], |r| r.held), 0);
        assert_eq!(queue.hold.window.let_go.iter().sum::<u64>(), 1);
        assert_eq!(
            most(&after, |r| r.stood),
            0,
            "the queue is full again before it holds"
        );
        let later = queue.run(200, CARD);
        let (then, now) = (mean(&before[200..], |r| r.held), mean(&later, |r| r.held));
        assert!(then.abs_diff(now) < 1_000, "{then} {now}");
    }
}

#[test]
fn where_the_game_goes_on_a_hold_ends_without_a_short_tick() {
    for (load, why) in [
        (PROCESSOR, Why::Processor),
        (
            Load {
                not_now: Some(Why::Limit),
                ..CARD
            },
            Why::Limit,
        ),
    ] {
        let mut queue = Queue::new();
        queue.run(300, CARD);
        let last = queue.rows[299].held;
        let rows = queue.run(12, load);
        assert_eq!(queue.hold.window.let_go[why as usize], 1);
        assert_eq!(rows[11].held, 0);
        if why == Why::Limit {
            let mut before = last;
            for row in &rows {
                assert_eq!(row.held, before.saturating_sub(FADE_US));
                before = row.held;
            }
        }
    }
    // What is the title's own is so at once, also while a hold fades.
    for why in [Why::Titles, Why::Hidden, Why::LongFrame, Why::NoFrames] {
        let mut hold = Hold::new();
        (hold.lead, hold.held) = (40_000, 14_000);
        hold.let_go(why, 1_000_000);
        assert_eq!(hold.step(1_000_000, 9, 1_000_000), Step::Go, "{why:?}");
        (hold.lead, hold.held) = (40_000, 14_000);
        hold.let_go(Why::Limit, 1_000_000);
        assert_eq!(
            hold.step(1_000_000, 9, 1_000_000),
            Step::Until(1_000_000 + 14_000 - FADE_US)
        );
        hold.let_go(why, 1_000_000);
        assert_eq!(hold.step(1_000_000, 9, 1_000_000), Step::Go, "{why:?}");
    }
}

#[test]
fn generation_stopping_cancels_an_outstanding_deadline() {
    let mut hold = Hold::new();
    (hold.lead, hold.period) = (40_000, 20_000);
    hold.landed = Some((8, 1_000_000));
    let now = 1_001_000;
    assert_eq!(hold.step(now, 11, now), Step::Until(now + 15_000));
    hold.arrive(now, Err(Why::NoFrames));
    assert_eq!(hold.step(now, 11, now), Step::Go);
}

#[test]
fn a_late_wake_cannot_extend_the_next_fade_past_three_quarters() {
    let mut hold = Hold::new();
    (hold.lead, hold.period) = (40_000, 16_000);
    hold.ticked(5, 1_020_000, 1_000_000);
    hold.arrive(1_021_000, Err(Why::Limit));
    assert_eq!(hold.step(1_021_000, 6, 1_021_000), Step::Until(1_033_000));
}

#[test]
fn a_pc_that_slept_or_a_stall_never_holds_a_tick() {
    for asleep in [200_000, 300_000_000] {
        // It slept while the tick was held; then the hold fades.
        let mut hold = Hold::new();
        (hold.lead, hold.period) = (40_000, 22_900);
        hold.ticked(5, 1_000_000 + asleep, 1_000_000);
        assert!(hold.held <= HELD_MOST_US);
        let now = 1_000_000 + asleep;
        hold.let_go(Why::Processor, now);
        assert!(hold.fading < HELD_MOST_US);
        let most = hold.period * 3 / 4;
        assert_eq!(hold.step(now, 6, now), Step::Until(now + most));
        // And whatever stands there.
        hold.fading = asleep;
        assert_eq!(hold.step(now, 6, now), Step::Until(now + most));
    }
    // The loop's own guard: by the clock, and nothing for a clock gone back.
    let end = 1_000_000 + HELD_MOST_US;
    assert_eq!(latest(1_000_000, 1_000_000), Some(end));
    assert_eq!(latest(1_000_000, end - 1), Some(end));
    assert_eq!(latest(1_000_000, end), None);
    assert_eq!(latest(1_000_000, 400_000_000), None);
    assert_eq!(latest(1_000_000, 999_999), None);
}

#[test]
fn a_tick_behind_a_gap_is_not_held() {
    for fades in [false, true] {
        let mut queue = Queue::new();
        queue.run(300, CARD);
        let now = queue.done + GAP_US;
        queue.tell(now);
        // (Something was sent a moment ago: that alone does not say it.)
        queue.hold.last_sent = now;
        if fades {
            queue.hold.let_go(Why::Limit, now);
            assert_ne!(queue.hold.fading, 0);
        }
        let asked = if fades { Err(Why::Limit) } else { Ok(13_740) };
        queue.hold.arrive(now, asked);
        assert_eq!((queue.hold.lead, queue.hold.fading), (0, 0));
        assert_eq!(queue.hold.step(now, queue.number + 1, now), Step::Go);
    }
}

#[test]
fn what_the_card_stood_in_a_menu_counts_for_no_frame() {
    let mut hold = Hold::new();
    hold.period = 22_900;
    let mut sent = |number: u64, now: u64, stood: u64| {
        hold.ticked(number, now - 20_000, now - 20_000);
        hold.sent(number, now, stood);
        (hold.stood & 1, std::mem::take(&mut hold.window.stood_us))
    };
    assert_eq!(sent(1, 1_000_000, 900_000), (0, 0), "the first of all");
    assert_eq!(sent(2, 1_023_000, 900), (1, 900), "as it is in play");
    // Ten minutes in the map.
    assert_eq!(sent(3, 601_000_000, 599_000_000), (0, 0));
    assert_eq!(sent(4, 601_023_000, 700), (1, 700));
}

#[test]
fn from_a_light_place_into_a_heavy_one_the_hold_does_not_stay_away() {
    // The title is just the limit there: it is tried, and ends again.
    let light = Load {
        card: 15_000,
        render: 18_500,
        stall: 3_000,
        ..CARD
    };
    let mut queue = Queue::new();
    queue.run(200, CARD);
    for _ in 0..7 {
        queue.run(900, light);
        // A cutscene, a menu or a hitch every ten seconds.
        for frame in 0..900 {
            queue.frame(Load {
                not_now: (frame % 440 < 25).then_some(Why::Titles),
                ..CARD
            });
        }
        let heavy = &queue.rows[queue.rows.len() - 900..];
        let felt = heavy[10..].iter().position(|r| r.delay < 55_000);
        assert!(felt.is_some_and(|frames| frames < 100), "{felt:?}");
        assert!(queue.hold.exits <= 1);
    }
    assert!(queue.hold.window.let_go[Why::Processor as usize] >= 7);
}

#[test]
fn a_whole_queue_ends_a_long_wait_for_the_next_try() {
    let mut queue = Queue::new();
    queue.run(10, CARD);
    let now = queue.done;
    (queue.hold.exits, queue.hold.ended) = (5, now);
    queue.hold.retry = now + (RETRY_US << 4);
    let rows = queue.run(200, CARD);
    let first = rows.iter().position(|r| r.held > 300).unwrap() as u64;
    let (waited, frame) = (first * CARD.card, 3 * CARD.card);
    assert!(
        (RETRY_US - frame..RETRY_US + 2 * frame).contains(&waited),
        "{waited}"
    );
    // Half a frame in front of the card says nothing.
    let mut queue = Queue::new();
    queue.ahead = 11_000;
    queue.run(10, CARD);
    queue.hold.retry = queue.done + (RETRY_US << 4);
    queue.hold.ended = queue.done;
    assert_eq!(most(&queue.run(200, CARD), |r| r.held), 0);
}

#[test]
fn a_queue_that_is_short_by_itself_is_left_alone_while_the_card_stands() {
    let play = |ahead: u64| {
        let mut queue = Queue::new();
        queue.ahead = ahead;
        for frame in 0..300 {
            if frame % 30 == 0 {
                // (It stood a little, now and then.)
                queue.hold.since_stood = 0;
            }
            queue.frame(CARD);
        }
        queue
    };
    let mut queue = play(9_000);
    assert_eq!(most(&queue.rows, |r| r.held), 0);
    // Two seconds without: the frames that wait on the title's side go.
    assert!(mean(&queue.run(200, CARD)[150..], |r| r.held) > 10_000);
    assert!(
        mean(&play(20_000).rows[200..], |r| r.held) > 12_000,
        "a whole one"
    );
}

#[test]
fn what_the_queue_holds_by_itself_is_not_learned_with_a_hold() {
    let mut hold = Hold::new();
    (0..32).for_each(|_| hold.learn_base(9_000));
    hold.lead = 40_000;
    (0..32).for_each(|_| hold.learn_base(14_000));
    assert_eq!(hold.base, 9_000);
    hold.lead = 0;
    hold.learn_base(14_000);
    assert_eq!(hold.base, 14_000);
}

#[test]
fn behind_a_load_the_hold_is_back_within_two_seconds() {
    // As in the logs: 320 ms from a tick until its frame was sent, for the
    // first frames of the world.
    for waited in [10, 30, 60] {
        let mut queue = Queue::new();
        for _ in 0..waited {
            queue.frame(CARD);
            let number = queue.number;
            let ticked = &mut queue.hold.frame(number).unwrap().ticked;
            *ticked = ticked.saturating_sub(280_000);
        }
        queue.run(200, CARD);
        let rows = &queue.rows;
        let first = rows.iter().position(|r| r.held > 300).unwrap();
        assert!(first < waited + 25, "{waited}: {first}");
        assert!(rows[waited + 100..].iter().all(|r| r.delay < 55_000));
        assert!(rows[3..].iter().all(|r| r.stood < STOOD_US));
    }
}

#[test]
fn many_hitches_do_not_lower_the_goal() {
    let mut queue = Queue::new();
    queue.run(300, CARD);
    let goal = queue.hold.goal();
    for _ in 0..8 {
        queue.frame(Load {
            stall: 100_000,
            ..CARD
        });
        queue.run(250, CARD);
        assert!(
            queue.hold.goal() + 1_500 >= goal,
            "{} {goal}",
            queue.hold.goal()
        );
    }
}

#[test]
fn from_2x_to_3x_and_back_the_hold_stays() {
    let mut queue = Queue::new();
    queue.run(300, CARD);
    // One more picture, 1.5 ms more for the card.
    let three = queue.run(
        300,
        Load {
            card: 24_400,
            ..CARD
        },
    );
    let two = queue.run(300, CARD);
    for rows in [three, two] {
        assert!(rows.iter().all(|r| r.held > 9_000 && r.depth >= 9_000));
        assert!(rows.iter().filter(|r| r.stood >= STOOD_US).count() <= 2);
        assert_eq!(rows[50..].iter().filter(|r| r.stood >= STOOD_US).count(), 0);
    }
    assert_eq!(queue.hold.window.let_go, [0; WHYS]);
}

#[test]
fn a_hidden_window_a_limit_and_a_loading_screen_let_go_at_once() {
    for why in [Why::Hidden, Why::Limit, Why::Titles] {
        let mut queue = Queue::new();
        queue.run(300, CARD);
        let rows = queue.run(
            100,
            Load {
                not_now: Some(why),
                ..CARD
            },
        );
        // (With a limit the ticks go back to their own time in steps.)
        let behind = if why == Why::Limit { 5 } else { 0 };
        assert_eq!(most(&rows[behind..], |r| r.held), 0);
        assert_eq!(queue.hold.window.let_go[why as usize], 1);
        assert!(queue.run(100, CARD)[99].held > 12_000, "back by itself");
    }
    let mut queue = Queue::new();
    queue.run(300, CARD);
    // (Under the gap that ends a hold by itself: [`GAP_US`].)
    let now = queue.done + 100_000;
    queue.tell(now);
    queue.hold.arrive(now, Ok(9_160));
    assert_eq!(queue.hold.step(now, queue.number + 1, now), Step::Go);
    assert_eq!(queue.hold.window.let_go[Why::NoFrames as usize], 1);
}

#[test]
fn no_sum_holds_a_tick_for_a_whole_frame() {
    let mut queue = Queue::new();
    queue.run(300, CARD);
    let now = queue.done;
    queue.tell(now);
    // A number that is off: the end of a frame far ahead.
    let step = queue.hold.step(now, queue.number + 5, now);
    assert!(matches!(step, Step::Until(at) if at - now <= queue.hold.period * 3 / 4));
    assert_eq!(queue.hold.step(now, queue.number + 6, now), Step::Go);
}

#[test]
fn at_30_frames_a_second_the_queue_reaches_over_the_titles_pause() {
    let mut queue = Queue::new();
    queue.ahead = 30_000;
    let load = Load {
        card: 33_333,
        jitter: 0,
        ..CARD
    };
    queue.run(150, load);
    let rows = queue.run(300, load);
    // The title sends for 11 ms of the 33.3.
    assert!(queue.hold.goal() > 23_000 && rows.iter().all(|r| r.depth > 22_300));
    assert_eq!(most(&rows, |r| r.stood), 0);
    assert!(mean(&rows, |r| r.held) > 20_000);
}

#[test]
fn a_card_done_early_wakes_the_tick_and_stands_far_less() {
    // A drained queue, and then another scene, much lighter from one frame to
    // the next. The ticks under way were timed for the old one: some of it the
    // card stands either way.
    for asked in [None, Some(10_000), Some(18_000)] {
        let [woken, asleep] = [true, false].map(|wakes| {
            let mut queue = Queue::new();
            (queue.asked, queue.wakes) = (asked, wakes);
            let load = |card| Load {
                card,
                jitter: 0,
                ..CARD
            };
            let before = queue.run(400, load(33_333));
            assert!(before[300..].iter().all(|r| r.held > 20_000));
            let rows = queue.run(60, load(13_000));
            rows.iter().map(|r| r.stood).sum::<u64>()
        });
        assert!(asleep > woken + 20_000, "{asked:?}: {woken} {asleep}");
    }
}

#[test]
fn a_queue_of_uneven_depth_is_drained_too() {
    // As in a trace of 25 Dec: 8 to 9 ms, now and then a stretch of 14. With
    // the highest that was seen as what the queue holds, the ticks were held
    // for 4 ms of 14 and nearly all of the frames went on waiting.
    let mut queue = Queue::new();
    let mut run = |frames: usize| {
        let from = queue.rows.len();
        for frame in from..from + frames {
            queue.ahead = if frame % 40 < 6 {
                14_000
            } else {
                7_500 + (frame as u64 % 3) * 500
            };
            queue.frame(CARD);
        }
        queue.rows[from..].to_vec()
    };
    let free = run(24);
    run(276);
    let steady = run(1_200);
    assert!(mean(&steady, |r| r.delay) + 35_000 < mean(&free[8..], |r| r.delay));
    assert!(mean(&steady, |r| r.held) > 12_000);
    assert!(mean(&steady, |r| r.stood) < 50);
    assert_eq!(queue.hold.window.let_go, [0; WHYS]);
}

#[test]
fn what_was_learned_from_a_card_that_stood_ends_with_the_hold() {
    for why in [
        Why::Processor,
        Why::LongFrame,
        Why::NoFrames,
        Why::Hidden,
        Why::Another,
        Why::Limit,
        Why::Titles,
    ] {
        let mut hold = Hold::new();
        (hold.lead, hold.least, hold.least_way) = (40_000, 14_000, 26_000);
        hold.let_go(why, 1_000_000);
        assert_eq!((hold.lead, hold.least, hold.floor()), (0, 0, 0), "{why:?}");
    }
    let mut hold = Hold::new();
    (hold.least, hold.least_way) = (14_000, 26_000);
    hold.way = 20_000;
    assert_eq!(hold.floor(), 34_000, "a faster title");
    hold.way = 40_000;
    assert_eq!(hold.floor(), 40_000, "frames that wait on its side");
}

#[test]
fn a_hold_turned_on_anew_while_frames_are_under_way_is_back_at_once() {
    let mut queue = Queue::new();
    queue.run(3_000, CARD);
    // ([`anew`]: the frames under way land in a hold that knows none of them.)
    queue.hold = Hold::new();
    assert!(
        queue
            .to_come
            .iter()
            .any(|(.., what)| matches!(what, What::Landed))
    );
    let rows = queue.run(100, CARD);
    assert_eq!(most(&rows[..LEARN as usize], |r| r.held), 0);
    assert!(rows[40..].iter().all(|r| r.held > 12_000));
}

#[test]
fn a_limit_binds_only_where_the_frames_keep_to_it() {
    assert!(!cap_binds(None, 22_900, false));
    assert!(
        !cap_binds(Some(16_667), 22_900, false),
        "60 asked for, 44 reached"
    );
    assert!(cap_binds(Some(25_000), 25_100, false) && cap_binds(Some(25_000), 25_100, true));
    assert!(cap_binds(Some(16_667), 18_000, false) && !cap_binds(Some(16_667), 18_000, true));
    assert!(cap_binds(Some(16_667), 0, false), "not known yet");
}

#[test]
fn v_sync_ends_the_hold_only_at_what_the_screen_follows() {
    // 164 Hz follows 156.5 pictures: 78 frames of the title's at 2x, 52 at 3x.
    for held in [false, true] {
        assert!(!screen_binds(164.0, 2, 22_900, held), "44 at 2x");
        assert!(!screen_binds(164.0, 3, 23_460, held), "43 at 3x");
        assert!(!screen_binds(164.0, 2, 14_300, held), "70 at 2x");
        assert!(screen_binds(164.0, 2, 12_780, held));
        assert!(
            screen_binds(164.0, 2, 12_200, held),
            "the screen's own rate"
        );
        assert!(screen_binds(164.0, 3, 19_100, held));
        // 60 Hz shows no more than 30 frames of the title's at 2x.
        assert!(screen_binds(60.0, 2, 33_333, held) && screen_binds(60.0, 2, 22_900, held));
        assert!(!screen_binds(60.0, 2, 40_000, held));
        assert!(screen_binds(0.0, 2, 22_900, held), "a screen not known");
        assert!(screen_binds(164.0, 2, 0, held), "frames not known yet");
    }
    assert!(screen_binds(164.0, 3, 19_900, false) && !screen_binds(164.0, 3, 19_900, true));
}

#[test]
fn a_real_frame_limit_and_a_screen_limit_count_different_frames() {
    for held in [false, true] {
        for fps in [30, 45, 60, 120] {
            let period = 1_000_000 / fps;
            assert_eq!(cap_binds(Some(16_667), period, held), fps >= 60);
            for pictures in [2, 3, 4] {
                let shown = fps * u64::from(pictures);
                assert_eq!(screen_binds(120.0, pictures, period, held), shown >= 120);
                assert_eq!(screen_binds(165.0, pictures, period, held), shown >= 165);
            }
        }
    }
    // At 135 pictures/s on 144 Hz the hold may continue but cannot start.
    assert!(screen_binds(144.0, 3, 22_222, false));
    assert!(!screen_binds(144.0, 3, 22_222, true));
}

#[test]
fn a_frames_number_goes_from_its_tick_to_its_present() {
    let mut chain = Chain::new();
    let first = chain.tick();
    chain.built();
    chain.built();
    chain.posted(0);
    let second = chain.tick();
    assert_eq!(second, first + 1);
    chain.submit_begins();
    assert_eq!(chain.submitting, first);
    // A tick that builds nothing gives its number on.
    assert_eq!(chain.tick(), second);
    chain.built();
    // The render thread shows the frame before again, then a loading frame.
    chain.posted(5);
    chain.posted(0);
    chain.submit_begins();
    assert_eq!(chain.submitting, 0);
    assert_eq!(chain.tick(), second + 1);
    chain.submit_begins();
    assert_eq!(chain.submitting, 0);
}

#[test]
fn the_line_says_what_was_held_and_let_go() {
    let mut queue = Queue::new();
    assert_eq!(text(&queue.hold, &queue.hold.window), None);
    queue.run(300, CARD);
    queue.hold.let_go(Why::Hidden, 0);
    let said = text(&queue.hold, &queue.hold.window).unwrap();
    assert!(
        said.contains("let go 1 times") && said.contains("window hidden 1"),
        "{said}"
    );
    assert!(!said.contains('\n'));
}

/// A 20 ms queue cannot cover all of the gap between lists at 30 fps.
/// As it drains, eight short stands in sixteen frames used to be mistaken
/// for a processor at its limit, letting the queue fill again and again.
#[test]
fn consecutive_short_stands_at_30_fps_do_not_end_the_hold() {
    for wake_on_stand in [false, true] {
        for jitter in [0, 100, 500] {
            let mut queue = Queue::new();
            queue.pauses = true;
            queue.wake_on_stand = wake_on_stand;
            let load = Load {
                card: 33_333,
                jitter,
                ..CARD
            };
            queue.run(300, load);
            let rows = queue.run(600, load);
            let case = (wake_on_stand, jitter);
            assert_eq!(queue.hold.window.let_go, [0; WHYS], "{case:?}");
            assert!(mean(&rows, |r| r.delay) < 50_000, "{case:?}");
            assert!(mean(&rows, |r| r.stood) < 100, "{case:?}");
        }
    }
}

/// No tick is held from the eighth frame on: a third stand in a row is waited for, and
/// the hold then fades.
#[test]
fn a_title_that_becomes_the_limit_is_let_go_two_frames_later() {
    let mut queue = Queue::new();
    queue.run(300, CARD);
    assert!(queue.hold.lead != 0);
    let turning = queue.run(8, PROCESSOR);
    assert_eq!(turning[7].held, 0);
    assert_eq!(queue.hold.window.let_go[Why::Processor as usize], 1);
    let after = queue.run(600, PROCESSOR);
    assert_eq!(most(&after, |r| r.held), 0);
    assert!(mean(&after, |r| r.interval) <= PROCESSOR.render);
}

/// 48 stands in 1,800 frames, none of a whole millisecond.
#[test]
fn what_the_titles_pause_needs_is_found_by_the_floor_alone() {
    let mut queue = Queue::new();
    (queue.ahead, queue.pauses, queue.asked) = (24_000, true, Some(8_000));
    let load = Load {
        render: 14_000,
        ..CARD
    };
    queue.run(600, load);
    let rows = queue.run(1_800, load);
    let stands = rows.iter().filter(|r| r.stood >= STOOD_US).count();
    assert!(stands <= 60, "{stands}");
    assert!(most(&rows, |r| r.stood) < 1_000 && mean(&rows, |r| r.stood) < 50);
    assert!(mean(&rows, |r| r.held) > 12_000 && mean(&rows, |r| r.depth) < 14_000);
    assert_eq!(queue.hold.window.let_go, [0; WHYS]);
}

#[test]
fn a_single_stall_of_the_titles_costs_little_and_not_for_long() {
    let mut queue = Queue::new();
    queue.run(300, CARD);
    let before = mean(&queue.rows[250..], |r| r.delay);
    queue.frame(Load {
        stall: 14_000,
        ..CARD
    });
    let behind = queue.run(60, CARD);
    assert!(queue.hold.least > 12_000, "it is kept from standing again");
    assert_eq!(most(&behind, |r| r.stood), 0);
    let cost = mean(&behind[20..], |r| r.delay).saturating_sub(before);
    assert!((500..2_000).contains(&cost), "{cost}");
    let later = queue.run(300, CARD);
    assert!(mean(&later[200..], |r| r.delay) < before + 700);
    assert_eq!(queue.hold.window.let_go, [0; WHYS]);
}

/// A hold at 28 ms a frame whose tick is held each time: from a tick to its
/// frame sent 34 ms, a goal of 16.
fn heavy(lead: u64) -> Hold {
    let mut hold = Hold::new();
    (hold.period, hold.way, hold.base) = (28_000, 34_000, 25_000);
    (hold.asked_us, hold.lead) = (16_000, lead);
    assert_eq!(hold.goal(), 16_000);
    // (The first of all says nothing of a stand.)
    frame(&mut hold, 1, 0);
    hold
}

fn frame(hold: &mut Hold, number: u64, stood: u64) {
    let now = 1_000_000 + number * 28_000;
    hold.ticked(number, now, now - 10_000);
    hold.sent(number, now + 10_000, stood);
}

#[test]
fn a_stand_moves_the_floor_from_the_goal_and_never_from_a_lead_not_yet_down() {
    // 26 ms in the queue, still to be drained to 16.
    let mut hold = heavy(60_000);
    frame(&mut hold, 2, 6_000);
    assert_eq!(
        (hold.lead, hold.floor_us()),
        (60_000, 17_500),
        "1.5 ms at most"
    );
    // It sinks from the next frame on, and nothing steps down behind it.
    (3..13).for_each(|number| frame(&mut hold, number, 0));
    assert_eq!(hold.floor_us(), 17_420);
    // Another within 16 frames counts whole, from where the floor is.
    frame(&mut hold, 13, 3_000);
    assert_eq!((hold.lead, hold.floor_us()), (60_000, 20_420));
    frame(&mut hold, 14, 0);
    frame(&mut hold, 15, 30_000);
    assert_eq!(hold.floor_us(), 20_412 + 4_000, "4 ms at most");
    // Sixteen frames on it is one by itself again.
    (16..32).for_each(|number| frame(&mut hold, number, 0));
    let floor = hold.floor_us();
    assert_eq!(floor, 24_412 - 16 * 8);
    frame(&mut hold, 32, 2_000);
    assert_eq!(hold.floor_us(), floor + 500);

    // A lead that is down goes up at once, by as much as the floor.
    let mut hold = heavy(50_000);
    frame(&mut hold, 2, 2_000);
    assert_eq!((hold.lead, hold.floor_us()), (50_500, 16_500));
    // In a long quiet time the floor is gone and the goal steers.
    (3..2_100).for_each(|number| frame(&mut hold, number, 0));
    assert_eq!((hold.least, hold.floor_us()), (0, 0));
    assert!(
        hold.since_stood < QUIET,
        "what the beginning of a hold goes by"
    );
}

#[test]
fn consecutive_stands_get_extra_room_only_while_the_floor_is_falling() {
    let mut hold = heavy(50_000);
    frame(&mut hold, 2, 400);
    assert_eq!(hold.floor_us(), 16_100);
    frame(&mut hold, 3, 400);
    assert_eq!(hold.floor_us(), 16_500);
    hold.way -= 500;
    frame(&mut hold, 4, 400);
    assert_eq!(hold.floor_us(), 18_000);
    frame(&mut hold, 5, 0);
    hold.way -= 500;
    frame(&mut hold, 6, 400);
    assert_eq!(hold.floor_us(), 18_392);
}

#[test]
fn frames_ticked_before_the_floor_moved_do_not_move_it_again() {
    let mut hold = heavy(50_000);
    // Two are under way when the card stands.
    for number in [2, 3] {
        hold.ticked(number, 1_050_000 + number, 1_040_000);
    }
    hold.sent(2, 1_070_000, 2_000);
    hold.sent(3, 1_090_000, 1_900);
    assert_eq!((hold.lead, hold.floor_us()), (50_500, 16_500));
    // Nor does one that was not held.
    hold.ticked(4, 1_100_000, 1_099_800);
    hold.sent(4, 1_110_000, 1_900);
    assert_eq!((hold.lead, hold.floor_us()), (50_500, 16_500));
}

#[test]
fn three_long_stands_in_a_row_end_the_hold_and_two_do_not() {
    let let_go = |stands: &[u64]| {
        let mut hold = heavy(50_000);
        for (number, &stood) in (2..).zip(stands) {
            frame(&mut hold, number, stood);
        }
        assert_eq!(
            hold.lead == 0,
            hold.window.let_go[Why::Processor as usize] == 1
        );
        hold.lead == 0
    };
    assert!(!let_go(&[5_000, 5_000]));
    assert!(!let_go(&[5_000, 5_000, 0, 5_000, 5_000]));
    assert!(let_go(&[5_000, 5_000, 5_000]));
    assert!(let_go(&[500, 500, 2_000]));
    assert!(!let_go(&[5_000, 5_000, 1_999]), "the last one long");
    // Half of 16 frames, however short.
    let half = [0, 500].repeat(8);
    assert!(let_go(&half) && !let_go(&half[..15]));
}

/// The times of 1,100 real frames of a heavy scene: what the card took, and from
/// a tick to its frame sent where nothing waited. In us.
const HEAVY: &str = include_str!("rule_heavy.txt");

/// The title and the card of the simulator the rule was found with: the title is
/// never more than two frames past the card's last end, and the card has two
/// fifths of a frame early and the rest from 5 ms before it is sent whole. The
/// first 200 frames as they were, then one in which the title takes 35 ms more.
/// A row for each frame.
fn replay() -> (Hold, Vec<Row>) {
    const TICK: u64 = 8_000;
    const SENDS: u64 = 14_000;
    let mut hold = Hold::new();
    let mut to_come: Vec<(u64, u64, What)> = Vec::new();
    let mut rows: Vec<Row> = Vec::new();
    let tell = |hold: &mut Hold, to_come: &mut Vec<(u64, u64, What)>, now: u64| {
        to_come.sort_by_key(|&(at, number, _)| (at, number));
        while to_come.first().is_some_and(|&(at, ..)| at <= now) {
            let (at, number, what) = to_come.remove(0);
            match what {
                What::Started => hold.started(number, at),
                What::Sent(stood) => hold.sent(number, at, stood),
                What::Landed => hold.landed(number, at),
            }
        }
    };
    let frames = HEAVY.lines().map(|line| {
        let (card, way) = line.split_once(' ').unwrap();
        (card.parse::<u64>().unwrap(), way.parse::<u64>().unwrap())
    });
    let first = frames.clone().next().unwrap().0;
    let begin = 10_000_000;
    hold.landed = Some((0, begin));
    // When the card was done with the last frame, and with the one before.
    let (mut done, mut before) = (begin, begin - first);
    let (mut tick_end, mut last_sent) = (begin - 2 * first, begin - first);
    for (number, (card, way)) in (1..).zip(frames) {
        let way = way + if number == 201 { 35_000 } else { 0 };
        let arrived = tick_end;
        let mut now = arrived;
        tell(&mut hold, &mut to_come, now);
        let asked = share(hold.period);
        hold.arrive(now, Ok(asked));
        while let Step::Until(at) = hold.step(now, number, arrived) {
            let news = to_come.iter().filter_map(|&(done, _, what)| {
                (matches!(what, What::Landed) && now < done && done < at).then_some(done)
            });
            now = news.min().unwrap_or(at);
            tell(&mut hold, &mut to_come, now);
        }
        assert!(now - arrived <= HELD_MOST_US.min(hold.period * 3 / 4 + 1_000));
        hold.ticked(number, now, arrived);
        let flip = (now + TICK).max(before - 1_000);
        tick_end = flip + 400;
        let sent = (flip + (way - TICK).max(2_000))
            .max(last_sent + SENDS)
            .max(done - 1_000);
        let early = card * 42 / 100;
        let rest = (done.max(sent - 17_000) + early).max(sent - 5_000);
        let end = (rest + card - early).max(sent + 1_500);
        let row = Row {
            held: now - arrived,
            depth: end - sent,
            delay: end - now,
            interval: end - done,
            stood: (end - done).saturating_sub(card),
        };
        to_come.extend([
            (sent - 17_000, number, What::Started),
            (sent, number, What::Sent(row.stood)),
            (end, number, What::Landed),
        ]);
        rows.push(row);
        (before, done, last_sent) = (done, end, sent);
    }
    (hold, rows)
}

/// A stretch like one of real play, in which the log said a queue of 27.4, 27.0,
/// 25.5 and 22.8 ms with a goal of 16.7: one long frame, and what follows in
/// windows of five seconds.
#[test]
fn behind_a_long_frame_in_a_heavy_scene_the_queue_comes_down() {
    let near = |got: u64, ms: f64| (got as f64 / 1000.0 - ms).abs() < 0.1;
    let windows = |rows: &[Row]| -> Vec<(u64, u64)> {
        assert_eq!(rows.len(), 1_100);
        rows[200..1_085]
            .chunks(177)
            .map(|five| (mean(five, |r| r.depth), mean(five, |r| r.delay)))
            .collect()
    };
    let (hold, rows) = replay();
    let now = windows(&rows);
    for (got, (queue, delay)) in now.iter().zip([
        (20.3, 62.5),
        (19.3, 56.3),
        (18.5, 55.5),
        (16.6, 52.4),
        (16.5, 52.0),
    ]) {
        assert!(near(got.0, queue) && near(got.1, delay), "{now:?}");
    }
    assert_eq!(hold.window.let_go, [0; WHYS]);
    // (The long frame itself, and no other of note.)
    assert!(mean(&rows[377..], |r| r.stood) < 10);
}

/// Numbers out of nowhere, the same each time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % most
    }

    /// About `usual`, and one in forty anything up to twelve days.
    fn about(&mut self, usual: u64) -> u64 {
        if self.below(40) == 0 {
            self.below(1 << 40)
        } else {
            usual / 2 + self.below(usual)
        }
    }
}

#[test]
fn no_wild_input_holds_a_tick_longer_than_the_bound() {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let (mut waits, mut raised) = (0, 0);
    for _ in 0..300 {
        let mut hold = Hold::new();
        let mut now = 10_000_000;
        for number in 1..=200 {
            now += dice.about(22_000);
            if dice.below(20) == 0 {
                hold.lead = dice.about(50_000);
                hold.least = dice.about(14_000);
                hold.least_way = dice.about(30_000);
                hold.base = dice.about(20_000);
            }
            if dice.below(20) == 0 {
                hold.fading = dice.about(9_000);
            }
            let arrived = now;
            let asked = dice.about(14_000);
            hold.arrive(now, Ok(asked));
            let most = if hold.period == 0 && hold.lead == 0 {
                HELD_MOST_US
            } else {
                HELD_MOST_US.min(hold.period * 3 / 4)
            };
            while let Step::Until(at) = hold.step(now, number, arrived) {
                assert!(at > now && at - arrived <= most, "{hold:?}");
                waits += 1;
                now = at;
            }
            hold.ticked(number, now, arrived);
            assert!(hold.held <= HELD_MOST_US);
            hold.started(number, now + dice.about(2_000));
            let sent = now + dice.about(20_000);
            let stood = if dice.below(8) == 0 {
                dice.about(5_000)
            } else {
                0
            };
            let least = hold.least;
            hold.sent(number, sent, stood);
            raised += u32::from(hold.least > least);
            if dice.below(30) != 0 {
                hold.landed(number, sent + dice.about(14_000));
            }
        }
    }
    assert!(waits > 1_000 && raised > 50, "{waits} {raised}");
}

/// What lies in front of the card is a share of a frame, or what the title's pause needs.
#[test]
fn the_target_is_a_share_of_the_frame_or_the_titles_pause() {
    assert_eq!([16_000, 22_900, 25_000, 50_000].map(share), [12_000, 13_740, 15_000, 16_000]);
    let mut hold = Hold::new();
    (hold.period, hold.asked_us) = (22_900, 9_160);
    assert_eq!(hold.target(), 9_160);
    // The title sends for 11 ms and then nothing for 11.9.
    for (span, target) in [(11_000, 12_900), (5_000, 18_900), (500, 22_900)] {
        hold.span = span;
        assert_eq!(hold.target(), target);
    }
}

fn network() -> Option<Box<Forecast>> {
    Some(Box::new(Forecast::new().expect("the weights in the tree")))
}

#[test]
fn a_network_that_has_not_shown_itself_better_changes_nothing() {
    let load = Load { jitter: 2_000, ..CARD };
    let (mut with, mut without) = (Queue::new(), Queue::new());
    with.hold.forecast = network();
    assert!(with.hold.forecast.is_some() && without.hold.forecast.is_none());
    for n in 0..600 {
        with.hold.forecast.as_mut().unwrap().judged(None);
        with.frame(load);
        without.frame(load);
        let [a, b] = [&with, &without].map(|q| {
            let row = q.rows[n];
            (row.held, row.depth, row.delay, row.interval, row.stood)
        });
        assert_eq!(a, b, "frame {n}");
    }
}

#[test]
fn a_menu_opened_during_the_wait_cancels_the_forecast() {
    let mut queue = Queue::new();
    queue.hold.forecast = network();
    queue.run(200, CARD);
    let hold = &mut queue.hold;
    let now = queue.tick_end;
    let number = queue.number + 1;
    hold.arrive(now, Ok(12_000));
    hold.forecast.as_mut().unwrap().judged(Some(true));
    hold.step(now, number, now);
    assert!(hold.forecast.as_ref().unwrap().end(number).is_some());
    hold.let_go(Why::Titles, now);
    assert_eq!((hold.lead, hold.fading), (0, 0));
    assert_eq!(hold.forecast.as_ref().unwrap().end(number), None);
}

#[test]
fn what_the_network_says_stays_near_what_the_hold_thinks() {
    let mut queue = Queue::new();
    queue.hold.forecast = network();
    let mut said = 0;
    for n in 0..900u64 {
        let card = CARD.card + if n % 200 < 60 { 9_000 } else { 0 };
        queue.frame(Load { card, jitter: 3_000, ..CARD });
        let (number, period) = (queue.number, queue.hold.period);
        let Some((landed, at)) = queue.hold.landed else { continue };
        // A completion during frame() can change the verdict. Check every
        // available answer here, including the ones the rule beat.
        let forecast = queue.hold.forecast.as_mut().unwrap();
        forecast.judged(Some(true));
        let Some(end) = forecast.end(number) else { continue };
        let usual = at + (number - landed) * period;
        assert!(end + period / 2 + 10 >= usual && end <= usual + period + 10, "frame {n}");
        said += 1;
    }
    assert!(said > 700, "{said}");
}
