use super::*;

/// Frames that were measured, one a line: from its tick to its flip, and the
/// card's time for it, in us. 25 Dec, frame generation 2x, the card the limit,
/// ticks held: a camera that turns on the spot, and a walk.
const TURN: &str = include_str!("limit_turn.txt");
const WALK: &str = include_str!("limit_walk.txt");

fn recorded(text: &str) -> Vec<(u64, u64)> {
    let frames: Vec<_> = text
        .lines()
        .map(|line| {
            let (way, card) = line.split_once(' ').expect("two numbers");
            (way.parse().expect("us"), card.parse().expect("us"))
        })
        .collect();
    assert_eq!(frames.len(), 1200);
    frames
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keeps {
    /// As the title does it: only the finished frame waits.
    Flip,
    /// The tick too, an interval behind the last one: the rate and nothing else.
    Rate,
    /// The tick in step with its flip.
    Step,
}

#[derive(Clone, Copy, Debug)]
struct Row {
    tick: u64,
    flip: u64,
    /// The card is done with the picture that is made behind the flip.
    shown: u64,
}

/// The frames `FREE` first ones go as the title has them: all stages are full then.
const FREE: usize = 300;
/// From here on what is measured is the steady state.
const FROM: usize = 600;

/// The title's three threads one behind the other, each with one frame, a card,
/// and the flip's clock. The tick takes 8.4 ms, the rest of the way is the render
/// thread's; the picture that is made behind the flip takes the card 1.1 ms.
fn play(frames: &[(u64, u64)], interval: u64, keeps: Keeps) -> (Vec<Row>, Start) {
    const TICK: u64 = 8_400;
    let zero = 1_000_000;
    let mut start = Start::new();
    let (mut built, mut taken, mut rendered, mut sent, mut done) = (zero, zero, zero, zero, zero);
    let (mut last, mut slot) = (0, 0);
    let mut told: Vec<Flip> = Vec::new();
    let mut rows = Vec::new();
    for (n, &(way, card)) in frames.iter().enumerate() {
        let number = n as u64 + 1;
        let film = n < FREE;
        let keeps = if film { Keeps::Flip } else { keeps };
        let came = built.max(taken);
        let tick = match keeps {
            Keeps::Flip => came,
            Keeps::Rate => came.max(last + interval),
            Keeps::Step => {
                // (What was at its flip by now is known.)
                told.retain(|&flip| {
                    if flip.now <= came {
                        start.flipped(flip, interval);
                    }
                    flip.now > came
                });
                let tick = start.until(number, came, false);
                start.ticked(number, tick, came);
                tick
            }
        };
        last = tick;
        let posted = (tick + TICK).max(rendered);
        taken = posted;
        built = posted + 200;
        let begun = posted.max(sent);
        let first = (posted + 1_500).max(sent);
        rendered = (posted + way.saturating_sub(TICK + 1_000).max(3_000)).max(sent);
        let whole = rendered + 800;
        let own = (first.max(done) + card).max(whole + 1_500);
        // As `frame::wait`: the next tick of the clock, or at once if one has passed.
        let next = ((whole - zero) / interval + 1).max(slot + 1);
        let passed = next > slot + 1;
        slot = next - u64::from(passed);
        let due = zero + slot * interval;
        let flip = if passed { whole } else { whole.max(due) };
        sent = flip + 400;
        if keeps == Keeps::Step {
            let done = (own <= flip).then_some(own);
            told.push(Flip { number, came: whole, due, now: flip, done, ready: begun - posted });
        }
        done = own.max(flip) + 1_100;
        rows.push(Row { tick, flip, shown: done });
    }
    (rows, start)
}

fn middle(rows: &[Row], of: impl Fn(&Row) -> u64) -> u64 {
    let mut all: Vec<u64> = rows.iter().map(of).collect();
    all.sort_unstable();
    all[all.len() / 2]
}

fn delay(rows: &[Row]) -> u64 {
    middle(rows, |row| row.shown - row.tick)
}

/// Of 1,000 pictures, those that came more than 2 ms off their distance.
fn uneven(rows: &[Row], interval: u64) -> usize {
    let off = rows.windows(2).filter(|two| (two[1].shown - two[0].shown).abs_diff(interval) > 2_000);
    off.count() * 1000 / (rows.len() - 1)
}

#[test]
fn a_frame_waits_before_its_tick_and_not_behind_it() {
    // (Recorded frames, interval; the delay today; at most: the delay in step, pictures of 1,000 off their distance.)
    for (name, text, interval, today, most, off) in [
        ("turn, 40", TURN, 25_000, 75_000..76_000, 41_000, 7),
        ("walk, 40", WALK, 25_000, 75_000..76_000, 46_000, 15),
        ("turn, 30", TURN, 33_333, 100_000..101_000, 41_000, 3),
        ("walk, 30", WALK, 33_333, 100_000..101_000, 45_000, 3),
    ] {
        let frames = recorded(text);
        let (before, _) = play(&frames, interval, Keeps::Flip);
        let (after, start) = play(&frames, interval, Keeps::Step);
        let (before, after) = (&before[FROM..], &after[FROM..]);
        assert!(today.contains(&delay(before)), "{name}: {}", delay(before));
        assert!(delay(after) < most, "{name}: {} us, {start:?}", delay(after));
        let (was, is) = (uneven(before, interval), uneven(after, interval));
        assert!(is <= was + off, "{name}: {is} of 1,000 pictures uneven, {was} before");
        // The rate is the same: over 600 frames within one interval.
        let took = |rows: &[Row]| rows[rows.len() - 1].flip - rows[0].flip;
        assert!(took(after).abs_diff(took(before)) <= interval, "{name}");
    }
}

#[test]
fn a_wait_that_only_keeps_the_rate_leaves_the_delay() {
    let frames = recorded(TURN);
    for interval in [25_000, 33_333] {
        let (flip, _) = play(&frames, interval, Keeps::Flip);
        let (rate, _) = play(&frames, interval, Keeps::Rate);
        assert!(delay(&flip[FROM..]) - delay(&rate[FROM..]) < 3_000);
    }
}

#[test]
fn it_takes_no_more_than_three_seconds() {
    let (rows, _) = play(&recorded(TURN), 25_000, Keeps::Step);
    assert!(delay(&rows[FREE + 120..FREE + 145]) < 45_000);
    // And no tick is far from the one before: the world moves by even steps.
    let steps = rows[FREE..].windows(2).map(|two| two[1].tick - two[0].tick);
    assert!(steps.clone().max().unwrap() < 30_000 && steps.min().unwrap() > 20_000);
}

#[test]
fn a_late_frame_is_over_after_a_few() {
    let mut frames = recorded(WALK);
    frames[700].0 += 60_000;
    let (before, _) = play(&frames, 33_333, Keeps::Flip);
    let (after, _) = play(&frames, 33_333, Keeps::Step);
    let longest = |rows: &[Row]| rows[690..720].windows(2).map(|two| two[1].shown - two[0].shown).max().unwrap();
    // The price: the queue hid a part of it.
    assert!(longest(&before) < 60_000);
    assert!((80_000..95_000).contains(&longest(&after)), "{}", longest(&after));
    assert!(delay(&after[710..740]) < 55_000);
}

#[test]
fn a_limit_the_frames_do_not_reach_costs_no_frame() {
    let frames = recorded(TURN);
    let (before, _) = play(&frames, 16_667, Keeps::Flip);
    let (after, start) = play(&frames, 16_667, Keeps::Step);
    assert!(!start.binds());
    let took = |rows: &[Row]| rows[1199].shown - rows[FREE].shown;
    assert!(took(&after) <= took(&before) + 2_000, "{} {}", took(&after), took(&before));
}

#[test]
fn a_heavier_card_and_a_slower_title_find_a_new_lead() {
    let mut frames = vec![(26_000, 18_000); 700];
    frames.extend([(26_000, 23_500); 300]);
    frames.extend([(33_000, 18_000); 300]);
    let (rows, start) = play(&frames, 25_000, Keeps::Step);
    for part in [600..700, 850..1000, 1150..1300] {
        assert!(delay(&rows[part.clone()]) < 45_000, "{part:?}: {}", delay(&rows[part.clone()]));
        assert!(uneven(&rows[part], 25_000) < 20);
    }
    assert!(start.binds());
}

/// One whose ticks are held, with a limit of 40.
fn held() -> Start {
    let (_, start) = play(&recorded(TURN), 25_000, Keeps::Step);
    assert!(start.lead > 30_000 && start.unheld == 0);
    start
}

#[test]
fn cutscenes_and_menus_are_the_titles_own_from_their_first_tick() {
    let mut start = held();
    let (number, due) = start.flip.unwrap();
    // One that would wait for 17 ms.
    let came = due + 25_000 - start.lead as u64 - 17_000;
    assert_eq!(start.until(number + 1, came, false), came + 17_000);
    assert_eq!(start.until(number + 1, came, true), came);
    start.ticked(number + 1, came, came);
    assert_eq!(start.until(number + 2, came + 8_600, true), came + 8_600);
    assert_eq!((start.lead, start.left.len), (0, 0));
    // Behind it: from where the ticks are then, and nothing kept from before.
    assert_eq!(start.until(number + 2, came + 8_600, false), came + 8_600);
    start.ticked(number + 2, came + 8_600, came + 8_600);
    let due = due + 50_000;
    start.flipped(Flip { number: number + 2, came: due - 9_000, due, now: due, done: Some(due - 8_000), ready: 20_000 }, 25_000);
    let lead = (due - came - 8_600) as i64;
    assert!((lead - DRAIN_US..=lead).contains(&start.lead), "{} of {lead}", start.lead);
}

#[test]
fn no_wait_is_longer_than_a_frame_and_none_goes_by_old_flips() {
    let mut start = held();
    let (number, due) = start.flip.unwrap();
    assert_eq!(start.until(number + 5, due - 80_000, false), due - 80_000 + 25_000);
    let far = due + 10_000;
    assert_eq!(start.until(number + 6, far, false), far);
    assert_eq!(start.until(number, far, false), far);
}

#[test]
fn another_limit_begins_from_nothing_and_none_at_all_ends_it() {
    let mut start = held();
    let (number, due) = start.flip.unwrap();
    let flip = Flip { number: number + 1, came: due + 1, due: due + 16_667, now: due + 16_667, done: Some(due), ready: 0 };
    start.flipped(flip, 16_667);
    assert_eq!((start.lead, start.interval, start.left.len), (0, 16_667, 0));
    start.flipped(Flip { number: number + 2, ..flip }, 200_000);
    assert_eq!(start.flip, None);
    assert_eq!(start.until(number + 3, due, false), due);
}

#[test]
fn the_logs_line() {
    let mut start = held();
    let window = std::mem::take(&mut start.window);
    let said = start.text(&window).unwrap();
    assert!(said.contains("ticks held") && said.ends_with("at work"), "{said}");
    start.own = true;
    assert!(start.text(&window).unwrap().contains("a cutscene"));
    assert_eq!(start.text(&Window::default()), None);
}

/// How long a frame lay ready goes by its number: frames that were not noted, and those
/// no tick built, do not shift it to another one.
#[test]
fn a_frame_is_known_by_its_number() {
    let mut posted = Posted::new();
    posted.post(7, 1_000);
    posted.post(8, 2_000);
    // Two that were posted before anything was noted.
    for number in [5, 6] {
        posted.begin(number, 3_000);
        assert_eq!((posted.ready, posted.at.len()), (0, 2));
    }
    posted.begin(7, 9_000);
    assert_eq!((posted.ready, posted.at.len()), (8_000, 1));
    posted.post(0, 9_500);
    posted.begin(0, 9_600);
    assert_eq!(posted.ready, 0);
    posted.begin(8, 10_000);
    assert_eq!((posted.ready, posted.at.len()), (8_000, 0));
    for number in 20..40 {
        posted.post(number, 0);
    }
    assert_eq!(posted.at.len(), POSTED);
}
