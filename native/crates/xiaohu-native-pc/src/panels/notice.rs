//! Words that come over the picture by themselves for a few seconds: an achievement, a picture taken.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::brand::{self, cards};
use super::{Event, Pane, lock, tell};

/// How long each is seen.
const STAYS: Duration = Duration::from_secs(6);
/// How long one is seen that says why the game may not go on: it can come while somebody waits for the game to begin and looks away.
const LASTS: Duration = Duration::from_secs(40);
/// How long what a key just did is seen.
const BRIEF: Duration = Duration::from_millis(1800);
/// So many may wait; what comes then is only in the log.
const MOST: usize = 16;

/// What one says: a line in small letters, and what it is about.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Notice {
    /// (Nothing: only the text, and for a shorter time.)
    head: String,
    text: String,
    stays: Duration,
}

static WAITING: Mutex<VecDeque<Notice>> = Mutex::new(VecDeque::new());
static AT_ONCE: Mutex<Option<Notice>> = Mutex::new(None);
/// A line that stays while nothing else is said, until it is taken away: Photo Mode's keys. (A picture taken there has no panel of ours on it.)
static STRIP: Mutex<Option<String>> = Mutex::new(None);

/// Shows `line` wherever no other words are seen, from now until `None` takes it away. From any thread.
pub(crate) fn strip(line: Option<String>) {
    *lock(&STRIP) = line;
    tell(Event::Changed);
}

/// Shows it as soon as those before it have been seen. From any thread; it does not wait.
pub(crate) fn show(head: impl Into<String>, text: impl Into<String>) {
    put(Notice { head: head.into(), text: text.into(), stays: STAYS });
}

/// The same for what may keep the game from going on: it is seen for longer.
pub(crate) fn lasting(head: impl Into<String>, text: impl Into<String>) {
    put(Notice { head: head.into(), text: text.into(), stays: LASTS });
}

/// Whether one waits to be seen. (One may come before there is anybody to show it.)
pub(super) fn waits() -> bool {
    !lock(&WAITING).is_empty()
}

fn put(notice: Notice) {
    tracing::info!("notice: {}: {}", notice.head, notice.text);
    let mut waiting = lock(&WAITING);
    if waiting.len() < MOST {
        waiting.push_back(notice);
        drop(waiting);
        tell(Event::Changed);
    }
}

/// Shows what a key just did, at once and in the place of what is seen: that comes again afterwards, unless it was one of these.
pub(crate) fn brief(text: &str) {
    tracing::info!("notice: {text}");
    *lock(&AT_ONCE) = Some(Notice { head: String::new(), text: text.into(), stays: BRIEF });
    tell(Event::Changed);
}

/// The one that is seen, and until when.
#[derive(Default)]
pub(super) struct Notices {
    now: Option<(Notice, Instant)>,
    /// The line that stays, as it was looked at last.
    strip: Option<String>,
    /// It as it was painted last: what it says, over which picture.
    painted: Option<(String, [u32; 4], Arc<Pane>)>,
}

impl Notices {
    pub(super) fn until(&self) -> Option<Instant> {
        self.now.as_ref().map(|&(_, until)| until)
    }

    /// Goes on to the next one when it is time. Whether another is seen now, or none any more.
    pub(super) fn turn(&mut self, now: Instant) -> bool {
        let strip = lock(&STRIP).clone();
        let another_strip = std::mem::replace(&mut self.strip, strip) != self.strip;
        let at_once = lock(&AT_ONCE).take();
        let mut waiting = lock(&WAITING);
        if let Some(brief) = at_once {
            self.interrupt(brief, &mut waiting, now);
            return true;
        }
        self.turn_with(&mut waiting, now) || another_strip
    }

    fn interrupt(&mut self, brief: Notice, waiting: &mut VecDeque<Notice>, now: Instant) {
        if let Some((seen, until)) = self.now.replace((brief, now + BRIEF))
            && !seen.head.is_empty()
            && now < until
        {
            waiting.push_front(seen);
        }
    }

    fn turn_with(&mut self, waiting: &mut VecDeque<Notice>, now: Instant) -> bool {
        if self.until().is_some_and(|until| now < until) {
            return false;
        }
        let before = self.now.take().is_some();
        self.now = waiting.pop_front().map(|notice| {
            let until = now + notice.stays;
            (notice, until)
        });
        before || self.now.is_some()
    }

    /// Whether one is to be seen now.
    pub(super) fn is_seen(&self) -> bool {
        self.now.is_some() || self.strip.is_some()
    }

    /// Its words, as Classic has them in one line: what it is about, a colon, and the rest.
    fn says(&self) -> Option<String> {
        let said = self.now.as_ref().map(|(notice, _)| if notice.head.is_empty() { notice.text.clone() } else { format!("{}: {}", notice.head, notice.text) });
        said.or_else(|| self.strip.clone())
    }

    /// The one that is seen, over a picture of this size: in the middle of its top, below what is `there`.
    pub(super) fn pane(&mut self, picture: [u32; 2], there: &[[u32; 4]]) -> Option<Arc<Pane>> {
        let says = self.says()?;
        let bounds = brand::bounds(picture);
        let [_, _, width, height] = bounds;
        let inset = cards::notice_inset(width, height);
        if let Some((said, over, pane)) = &mut self.painted
            && (&*said, *over) == (&says, bounds)
        {
            let at = brand::at_top(bounds, pane.size, inset, there);
            if pane.at != at {
                *pane = Arc::new(Pane { at, size: pane.size, texels: pane.texels.clone() });
            }
            return Some(pane.clone());
        }
        // (The arrow in a circle is for what comes with the next start.)
        let drawn = cards::raster_notice(&says, says.to_lowercase().contains("next start"), width, height);
        if drawn.width + 2 * inset > width || drawn.height + 2 * inset > height {
            return None;
        }
        let pane = Arc::new(Pane { at: brand::at_top(bounds, drawn.size(), inset, there), size: drawn.size(), texels: drawn.texels() });
        self.painted = Some((says, bounds, pane.clone()));
        Some(pane)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_after_the_other_each_for_its_time() {
        let of = |text: &str| Notice { head: "head".into(), text: text.into(), stays: STAYS };
        let mut waiting = VecDeque::from([of("first"), of("second")]);
        let (mut notices, t) = (Notices::default(), Instant::now());
        assert!(notices.says().is_none());
        assert!(notices.turn_with(&mut waiting, t));
        assert_eq!(notices.says().unwrap(), "head: first");
        assert!(!notices.turn_with(&mut waiting, t + STAYS / 2));
        assert!(notices.turn_with(&mut waiting, t + STAYS));
        assert_eq!(notices.says().unwrap(), "head: second");
        assert!(notices.turn_with(&mut waiting, t + 2 * STAYS));
        assert!(notices.says().is_none() && !notices.turn_with(&mut waiting, t + 3 * STAYS));
        // One that matters more is still there when others would be gone.
        waiting.push_back(Notice { stays: LASTS, ..of("third") });
        assert!(notices.turn_with(&mut waiting, t + 4 * STAYS));
        assert!(!notices.turn_with(&mut waiting, t + 6 * STAYS) && notices.says().unwrap() == "head: third");
        assert!(notices.turn_with(&mut waiting, t + 4 * STAYS + LASTS) && notices.says().is_none());
    }

    #[test]
    fn a_line_that_stays_is_seen_while_nothing_else_is_said() {
        let (mut notices, t) = (Notices { strip: Some("keys".into()), ..Default::default() }, Instant::now());
        assert!(notices.is_seen() && notices.says().unwrap() == "keys");
        let mut waiting = VecDeque::from([Notice { head: "head".into(), text: "first".into(), stays: STAYS }]);
        assert!(notices.turn_with(&mut waiting, t));
        assert_eq!(notices.says().unwrap(), "head: first");
        assert!(notices.turn_with(&mut waiting, t + STAYS));
        assert_eq!(notices.says().unwrap(), "keys");
        notices.strip = None;
        assert!(!notices.is_seen() && notices.says().is_none());
    }

    #[test]
    fn what_a_key_did_is_seen_at_once_and_the_last_of_it_only() {
        let of = |head: &str, text: &str| Notice { head: head.into(), text: text.into(), stays: if head.is_empty() { BRIEF } else { STAYS } };
        let mut waiting = VecDeque::from([of("head", "first")]);
        let (mut notices, t) = (Notices::default(), Instant::now());
        notices.turn_with(&mut waiting, t);
        notices.interrupt(of("", "on"), &mut waiting, t + STAYS / 2);
        notices.interrupt(of("", "off"), &mut waiting, t + STAYS / 2);
        assert_eq!(notices.says().unwrap(), "off");
        assert!(!notices.turn_with(&mut waiting, t + STAYS / 2 + BRIEF / 2));
        assert!(notices.turn_with(&mut waiting, t + STAYS / 2 + BRIEF));
        assert_eq!(notices.says().unwrap(), "head: first");
    }
}
