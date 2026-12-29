use super::*;

#[test]
fn what_a_present_says_is_counted() {
    let shown = |pictures, answer| Shown { pictures, answer, on: 1 };
    assert_eq!([0, 1, 2, 4].map(|n| present_outcome(true, 0, &shown(n, 0))), [Ok(0), Ok(0), Ok(1), Ok(3)]);
    // A negative status return code or a negative frame-gen answer while enabled fails and never counts stale pictures.
    assert!(present_outcome(true, -3, &shown(2, 0)).is_err());
    assert!(present_outcome(true, 0, &shown(2, -4)).is_err());
    // A negative status return code is also caught while paused (`on == false`).
    assert!(present_outcome(false, -3, &shown(2, 0)).is_err());
    // While paused, stale `shown.answer` or `shown.pictures` neither trips an error nor counts generated frames.
    assert_eq!(present_outcome(false, 0, &shown(2, -4)), Ok(0));
    assert_eq!(present_outcome(false, 0, &shown(2, 0)), Ok(0));
    // (Above nought it only warns.)
    assert_eq!(present_outcome(true, 1, &shown(2, 2)), Ok(1));
}

#[test]
fn the_engines_frames_are_of_the_kind_the_swap_chain_is_made_for() {
    let said = generate::tests::SAID_LARGE;
    assert_eq!(flags(&generate::Said { inverted: true, vectors_jittered: false, vectors_size: said.render, ..said }), DEPTH_INVERTED);
    assert_eq!(flags(&generate::Said { inverted: false, vectors_jittered: true, vectors_size: [1, 1], ..said }), VECTORS_JITTERED | VECTORS_AT_OUTPUT);
}

#[test]
fn live_multiplier_change_pauses_before_set_count_and_keeps_working_count_on_refusal() {
    // Steady state does not pause or call `set_count`.
    let calls = std::cell::RefCell::new(Vec::new());
    let step = change_count(1, 1, 3, || { calls.borrow_mut().push("pause"); Ok(()) }, |n| { calls.borrow_mut().push("set"); assert_eq!(n, 1); 0 });
    assert_eq!(step, Ok(CountStep::Same));
    assert!(calls.borrow().is_empty());

    // Requests above `most` clamp before comparing, avoiding redundant pauses.
    assert_eq!(change_count(1, 3, 1, || { calls.borrow_mut().push("pause"); Ok(()) }, |_| 0), Ok(CountStep::Same));
    assert!(calls.borrow().is_empty());

    // Live 2x -> 3x pauses first so `reset` becomes 1, then calls `set_count(2)`.
    let log = std::cell::RefCell::new(Vec::new());
    let step = change_count(1, 2, 3, || { log.borrow_mut().push("pause"); Ok(()) }, |n| { log.borrow_mut().push("set"); assert_eq!(n, 2); 0 });
    assert_eq!(step, Ok(CountStep::Changed(2)));
    assert_eq!(log.into_inner(), ["pause", "set"]);

    // Driver refuses higher count mid-run: keeps working count and caps `most` to it.
    let mut paused = false;
    let step = change_count(1, 2, 3, || { paused = true; Ok(()) }, |_| -19);
    assert!(paused);
    assert_eq!(step, Ok(CountStep::Kept { count: 1, code: -19 }));

    // Driver refuses a lower count mid-run: the frame fails and is counted, or it would be asked for with every frame for ever.
    assert!(change_count(2, 1, 3, || Ok(()), |_| -19).is_err());

    // First-frame refusal (`current == 0`) still returns an error.
    assert!(change_count(0, 1, 3, || Ok(()), |_| -19).is_err());

    // Failure while pausing aborts before `set_count`.
    let mut set_called = false;
    assert!(change_count(1, 2, 3, || Err("pause failed".into()), |_| { set_called = true; 0 }).is_err());
    assert!(!set_called);
}

#[test]
fn frame_time_is_smoothed_clamped_on_hitches_and_reset_after_pauses() {
    let mut took = Took::default();
    let mut now = Instant::now();
    // First frame has no previous timestamp -> 0.0 (unknown).
    assert_eq!(took.one(now), 0.0);
    // Second frame seeds the EMA directly.
    now += Duration::from_millis(16);
    assert!((took.one(now) - 16.0).abs() < 0.01);
    // Single 100 ms hitch (< 250 ms) is clamped to 1.25x (20 ms) and blended by 1/8 -> 16.5 ms.
    now += Duration::from_millis(100);
    let after_hitch = took.one(now);
    assert!((after_hitch - 16.5).abs() < 0.05, "{after_hitch}");
    // A pause of 250 ms or more resets to 0.0 so pacing restarts cleanly.
    now += Duration::from_millis(250);
    assert_eq!(took.one(now), 0.0);
    // Sub-millisecond delta is floored to 1.0 ms.
    now += Duration::from_micros(200);
    assert!((took.one(now) - 1.0).abs() < 0.01);
    // `clear()` resets across menus or swap-chain changes.
    took.clear();
    assert_eq!(took.one(now + Duration::from_millis(16)), 0.0);
}

#[test]
fn non_finite_constants_and_empty_sizes_are_sanitized_or_rejected() {
    assert_eq!(finite_jitter([0.25, -0.5]), [0.25, -0.5]);
    assert_eq!(finite_jitter([f32::NAN, f32::INFINITY]), [0.0, 0.0]);
    assert_eq!(finite_jitter([f32::NEG_INFINITY, 0.1]), [0.0, 0.1]);
    assert_eq!(finite_scale([1.0, -1.0]), [1.0, -1.0]);
    assert_eq!(finite_scale([0.0, f32::NAN]), [1.0, 1.0]);
    assert_eq!(finite_scale([f32::INFINITY, 2.0]), [1.0, 2.0]);
    assert!(valid_sizes([1280, 720], [1280, 720], [1920, 1080]).is_ok());
    assert!(valid_sizes([0, 720], [1280, 720], [1920, 1080]).is_err());
    assert!(valid_sizes([1280, 720], [1280, 0], [1920, 1080]).is_err());
    assert!(valid_sizes([1280, 720], [1280, 720], [0, 1080]).is_err());
}

