//! The notice of a trophy won: a small card with a cup, as Classic shows it. Who is told and when is [`crate::achievements`]' matter; here is only how
//! it comes and where it lies; how it looks is [`cards::raster_trophy`]. (Places from Classic's `overlay/trophy.rs`.)
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

use super::brand::{self, cards};
use super::{Event, Pane, lock, tell};

/// What the cup is made of: by what a trophy is worth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Metal {
    Bronze,
    Silver,
    Gold,
}

/// Where the card lies. None of these reaches the lower third of the picture: there are the game's subtitles and its small map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    Top,
    TopLeft,
    TopRight,
    Left,
    Right,
}

#[derive(Clone, Debug)]
pub(crate) struct Card {
    pub(crate) heading: String,
    pub(crate) name: String,
    /// What it was won for; may be empty.
    pub(crate) about: String,
    pub(crate) metal: Metal,
    /// Of the usual size.
    pub(crate) size: f32,
    pub(crate) spot: Spot,
}

/// The card that is to be seen, and until when at the most.
static CARD: Mutex<Option<(Card, Instant)>> = Mutex::new(None);
/// Goes up with every change of it.
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// Shows it now, for `lasts` at the most. From any thread; it does not wait.
pub(crate) fn show(card: Card, lasts: Duration) {
    put(Some((card, Instant::now() + lasts)));
}

pub(crate) fn hide() {
    put(None);
}

fn put(card: Option<(Card, Instant)>) {
    *lock(&CARD) = card;
    CHANGES.fetch_add(1, Release);
    tell(Event::Changed);
}

/// What the panels' thread has seen of that.
#[derive(Default)]
pub(super) struct Seen {
    changes: u64,
    until: Option<Instant>,
}

impl Seen {
    /// Whether it is to be painted anew, or taken away. (Asked twenty times a second: a look at one number as long as nothing is there.)
    pub(super) fn turn(&mut self, now: Instant, another_size: bool) -> bool {
        let changes = CHANGES.load(Acquire);
        if changes != self.changes {
            self.changes = changes;
            self.until = lock(&CARD).as_ref().map(|&(_, until)| until);
            return true;
        }
        if self.until.is_some_and(|until| now >= until) {
            self.until = None;
            return true;
        }
        another_size && self.until.is_some()
    }

    /// The card over a picture of this size, beside what lies there already. None: there is none, or no room.
    pub(super) fn pane(&self, picture: [u32; 2], there: &[[u32; 4]]) -> Option<Pane> {
        let card = self.until.and_then(|_| lock(&CARD).as_ref().map(|(card, _)| card.clone()))?;
        let bounds = brand::bounds(picture);
        let [_, _, width, height] = bounds;
        let (drawn, inset) = (cards::raster_trophy(&card, width, height), cards::trophy_inset(width, height));
        let fits = drawn.width + 2 * inset <= width && drawn.height + 2 * inset <= height;
        fits.then(|| Pane { at: at(card.spot, bounds, drawn.size(), inset, there), size: drawn.size(), texels: drawn.texels() })
    }
}

/// Where a card of this `size` lies, `inset` from the picture's edges: below what is `there` in its place (left, top, width, height). Where that would
/// lead down to the subtitles it lies over it instead.
fn at(spot: Spot, [px, py, pw, ph]: [u32; 4], [w, h]: [u32; 2], inset: u32, there: &[[u32; 4]]) -> [u32; 2] {
    let x = match spot {
        Spot::TopLeft | Spot::Left => px + inset,
        Spot::Top => px + pw.saturating_sub(w) / 2,
        Spot::TopRight | Spot::Right => px + pw.saturating_sub(w + inset),
    };
    let start = match spot {
        // Its middle a little above the picture's.
        Spot::Left | Spot::Right => py + (ph * 2 / 5).saturating_sub(h / 2),
        _ => py + inset,
    };
    let gap = inset.max(8);
    let mut y = start;
    // (Each step leads below one more of them.)
    for _ in there {
        let under = there.iter().find(|&&[ox, oy, ow, oh]| ox < x + w + gap && ox + ow + gap > x && oy < y + h + gap && oy + oh + gap > y);
        let Some(&[_, oy, _, oh]) = under else { break };
        y = oy + oh + gap;
    }
    if y + h > py + ph * 2 / 3 { [x, start] } else { [x, y] }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(about: &str, spot: Spot) -> Card {
        Card { heading: "Achievement unlocked".into(), name: "Like paradise".into(), about: about.into(), metal: Metal::Gold, size: 1.0, spot }
    }

    #[test]
    fn a_card_lies_inside_every_picture() {
        let seen = Seen { changes: 0, until: Some(Instant::now()) };
        *lock(&CARD) = Some((card(&"Do this and that. ".repeat(8), Spot::TopRight), Instant::now()));
        for picture in [[1280, 720], [1920, 1080], [3440, 1440], [3840, 2160]] {
            let pane = seen.pane(picture, &[]).unwrap();
            assert_eq!(pane.texels.len() as u32, pane.size[0] * pane.size[1]);
            assert!(pane.at[0] + pane.size[0] < picture[0] && pane.at[1] > 0 && pane.size[1] < picture[1] / 6, "{picture:?} {:?}", pane.size);
        }
        assert!(Seen::default().pane([1280, 720], &[]).is_none());
        *lock(&CARD) = None;
    }

    #[test]
    fn it_lies_beside_what_is_there_and_never_on_the_subtitles() {
        let (picture, size) = ([0, 0, 1920, 1080], [400, 90]);
        let of = |spot, there: &[[u32; 4]]| at(spot, picture, size, 18, there);
        assert_eq!([of(Spot::Top, &[]), of(Spot::TopLeft, &[]), of(Spot::TopRight, &[])], [[760, 18], [18, 18], [1502, 18]]);
        assert_eq!([of(Spot::Left, &[]), of(Spot::Right, &[])], [[18, 387], [1502, 387]]);
        // Below the figures in its corner, and below what is below them.
        let figures = [1600, 18, 300, 200];
        assert_eq!(of(Spot::TopRight, &[figures]), [1502, 236]);
        assert_eq!(of(Spot::TopRight, &[[1500, 230, 400, 100], figures]), [1502, 348]);
        assert_eq!(of(Spot::TopLeft, &[figures]), [18, 18]);
        assert_eq!(of(Spot::TopRight, &[[1500, 18, 400, 700]]), [1502, 18]);
        // With black beside the picture it lies in the picture.
        assert_eq!(at(Spot::TopLeft, [240, 135, 1440, 810], size, 18, &[]), [258, 153]);
    }

    #[test]
    fn it_goes_by_itself_when_nobody_takes_it_away() {
        let (mut seen, now) = (Seen { changes: CHANGES.load(Acquire), until: None }, Instant::now());
        seen.until = Some(now + Duration::from_secs(5));
        assert!(seen.turn(now, true));
        assert!(seen.turn(now + Duration::from_secs(5), false) && seen.until.is_none());
    }
}
