//! A frame's share of the title's work on the levels of its textures
//! (`XIAOHU_MIPS_FRAME_US`, alias `VICTORY_MIPS_FRAME_US`, 3,000 by default).
//!
//! The title gathers what textures are to be sharper or coarser into jobs, and
//! begins every job that is due at one go, on the thread that records the
//! frame (`+0x4FD22D0`, `residency_update` for each). Driving into another part
//! of the city many are due at once, and that frame is longer by all of them.
//! Once a frame's jobs have taken its share, the next one is made due in the
//! frame after (its +0x88, which the title holds against its frame count and
//! sets anew at the job's next stage). At least one job begins in every frame.
//! What waits is sharp a frame or a few later.
//!
//! Where the title asks for all of them at once it does not look at that
//! number, nor where it waits for its textures and its frame count has stood
//! for 100 ms (`+0x1474E00`). On a loading screen and for five seconds after it
//! there is no share: the world is to be sharp when it comes.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SWITCH: &str = "XIAOHU_MIPS_FRAME_US";
const SWITCH_ALIAS: &str = "VICTORY_MIPS_FRAME_US";
const USUAL_US: u64 = 3_000;

/// The title's frame count (u32), which `+0x4FD2321` compares, and the byte
/// that is not 0 while its loading screen is up (`crate::loading_screen`).
/// Build 1.0.2.1, the one the replacements of `crate::mips` are for.
const FRAME: usize = 0xA94_37AC;
const LOADING: usize = 0x712_7450;
/// In a job: the first frame it is due in (u32).
const DUE: usize = 0x88;

/// So long after a loading screen there is no share.
const ARRIVING: Duration = Duration::from_secs(5);
/// How often the log says what the share did, at most.
const SAID: Duration = Duration::from_secs(60);

/// `None`: no share, all jobs that are due begin.
fn share_of(value: Option<&str>) -> Option<Duration> {
    let value = xiaohu_core::switch::unquoted(value.unwrap_or_default().trim()).trim();
    let us = match (value.parse::<u64>(), xiaohu_core::switch::on_off(value)) {
        (_, Some(false)) => return None,
        (_, Some(true)) | (Err(_), None) => USUAL_US,
        (Ok(us), None) => us.clamp(500, 50_000),
    };
    Some(Duration::from_micros(us))
}

fn share() -> Option<Duration> {
    static SHARE: OnceLock<Option<Duration>> = OnceLock::new();
    *SHARE.get_or_init(|| {
        let value = std::env::var(SWITCH).or_else(|_| std::env::var(SWITCH_ALIAS)).ok();
        let share = share_of(value.as_deref());
        if share.is_some() {
            xiaohu_core::few_cores::live::MIP_SHARE.set_up();
        }
        share
    })
}

/// What a stretch of the log's was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Seen {
    jobs: u64,
    put_off: u64,
    /// The most a frame's jobs took.
    longest: Duration,
}

struct Frames {
    frame: u32,
    spent: Duration,
    loading: Option<Instant>,
    seen: Seen,
    said: Option<Instant>,
}

impl Frames {
    const fn new() -> Frames {
        Frames {
            frame: 0,
            spent: Duration::ZERO,
            loading: None,
            seen: Seen { jobs: 0, put_off: 0, longest: Duration::ZERO },
            said: None,
        }
    }

    /// A job of `took` is begun in `frame`. Whether the next one is left to the
    /// next frame.
    fn begun(&mut self, now: Instant, frame: u32, took: Duration, loading: bool, share: Option<Duration>) -> bool {
        if self.frame != frame {
            (self.frame, self.spent) = (frame, Duration::ZERO);
        }
        self.spent += took;
        if loading {
            self.loading = Some(now);
        }
        if self.loading.is_some_and(|last| now.saturating_duration_since(last) < ARRIVING) {
            return false;
        }
        self.seen.jobs += 1;
        self.seen.longest = self.seen.longest.max(self.spent);
        share.is_some_and(|share| self.spent >= share)
    }

    /// What to say at `now`, if it is time and a frame's jobs came to `worth`.
    fn say(&mut self, now: Instant, worth: Duration) -> Option<Seen> {
        if now.saturating_duration_since(*self.said.get_or_insert(now)) < SAID {
            return None;
        }
        self.said = Some(now);
        let seen = std::mem::take(&mut self.seen);
        (seen.longest >= worth || seen.put_off > 0).then_some(seen)
    }
}

static FRAMES: Mutex<Frames> = Mutex::new(Frames::new());

/// A job begun at `began` is under way: the next one that is due waits for the
/// next frame if this one's share is used up.
///
/// # Safety
/// The title's image is at `base`, `pending` is where it keeps the first job
/// that has not begun, and its lock for textures is held.
pub(super) unsafe fn begun(base: usize, pending: usize, began: Instant) {
    let now = Instant::now();
    let share = share();
    // SAFETY: two values of the title's own data; it writes each in one piece.
    let (frame, loading) =
        unsafe { (((base + FRAME) as *const u32).read_volatile(), ((base + LOADING) as *const u8).read_volatile() != 0) };
    let mut frames = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
    let works = share.filter(|_| xiaohu_core::few_cores::live::MIP_SHARE.works());
    if frames.begun(now, frame, now.saturating_duration_since(began), loading, works) {
        // SAFETY: by contract; a job's record.
        let left = unsafe { put_off(super::get::<usize>(pending), frame) };
        frames.seen.put_off += u64::from(left);
    }
    let said = frames.say(now, share.unwrap_or(Duration::from_micros(USUAL_US)));
    drop(frames);
    if let Some(seen) = said {
        tracing::info!(
            jobs = seen.jobs,
            put_off = seen.put_off,
            longest_ms = format_args!("{:.1}", seen.longest.as_secs_f64() * 1e3),
            share_us = share.map(|s| s.as_micros() as u64),
            "levels of textures: jobs begun since the last such line, those left to the next frame, and the most one frame's took ({SWITCH})"
        );
    }
}

/// Makes the job at `job` due in the frame after `frame`, if there is one and
/// it is due now.
///
/// # Safety
/// `job` is 0 or a job's record, under the title's lock.
unsafe fn put_off(job: usize, frame: u32) -> bool {
    if job == 0 || frame == u32::MAX {
        return false;
    }
    // SAFETY: by contract.
    unsafe {
        let due = super::get::<u32>(job + DUE) <= frame;
        if due {
            super::put::<u32>(job + DUE, frame + 1);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn the_switch_takes_microseconds_and_words() {
        let usual = Some(3 * MS);
        for (value, want) in [
            (None, usual),
            (Some(""), usual),
            (Some("1"), usual),
            (Some("what"), usual),
            (Some("0"), None),
            (Some("off"), None),
            (Some("\"2000\""), Some(2 * MS)),
            (Some("5"), Some(Duration::from_micros(500))),
            (Some("9000000"), Some(50 * MS)),
        ] {
            assert_eq!(share_of(value), want, "{value:?}");
        }
    }

    #[test]
    fn jobs_past_a_frames_share_wait_and_each_frame_begins_one() {
        let (mut f, now) = (Frames::new(), Instant::now());
        let share = Some(3 * MS);
        assert!(!f.begun(now, 7, MS, false, share));
        assert!(!f.begun(now, 7, MS, false, share));
        assert!(f.begun(now, 7, MS, false, share), "three in all");
        assert!(!f.begun(now, 8, MS, false, share), "another frame");
        assert!(f.begun(now, 9, 20 * MS, false, share), "one long job is begun all the same");
        assert!(!f.begun(now, 10, 20 * MS, false, None), "no share");
        assert_eq!(f.seen, Seen { jobs: 6, put_off: 0, longest: 20 * MS });
    }

    #[test]
    fn nothing_waits_while_the_world_comes() {
        let (mut f, now) = (Frames::new(), Instant::now());
        assert!(!f.begun(now, 1, 20 * MS, true, Some(3 * MS)));
        assert!(!f.begun(now + 4_900 * MS, 2, 20 * MS, false, Some(3 * MS)));
        assert!(f.begun(now + 5_000 * MS, 3, 20 * MS, false, Some(3 * MS)));
        assert_eq!(f.seen.jobs, 1, "loading is not play");
    }

    #[test]
    fn the_log_hears_of_it_once_a_minute_and_only_if_there_was_something() {
        let (mut f, now) = (Frames::new(), Instant::now());
        assert_eq!(f.say(now, 3 * MS), None);
        f.seen = Seen { jobs: 9, put_off: 0, longest: MS };
        assert_eq!(f.say(now + SAID, 3 * MS), None, "nothing worth a line");
        f.seen = Seen { jobs: 9, put_off: 2, longest: 4 * MS };
        assert_eq!(f.say(now + SAID + MS, 3 * MS), None, "not yet");
        assert_eq!(f.say(now + 2 * SAID, 3 * MS), Some(Seen { jobs: 9, put_off: 2, longest: 4 * MS }));
        assert_eq!(f.seen, Seen::default());
    }

    #[test]
    fn only_a_job_that_is_due_is_put_off() {
        let mut job = [0u32; 0x90 / 4];
        let at = job.as_mut_ptr() as usize;
        // SAFETY: a record of the test's own.
        unsafe {
            assert!(!put_off(0, 5));
            assert!(put_off(at, 5) && !put_off(at, 5));
            assert_eq!(super::super::get::<u32>(at + DUE), 6);
            assert!(put_off(at, 6));
            assert!(!put_off(at, u32::MAX));
        }
        assert_eq!(job[DUE / 4], 7);
    }
}
