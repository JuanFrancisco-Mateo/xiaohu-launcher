//! `XIAOHU_FG_EVEN_AHEAD` (alias `VICTORY_FG_EVEN_AHEAD`, live as `even_ahead`
//! in `XIAOHU_AT`), default on, and only where a mod looks at presents: the
//! title's own picture is recorded before the list it goes behind has come.
//!
//! Why: a picture that goes behind a list of the title's
//! ([`even_show_inject`]) is sent by the title's submitting thread, with the
//! submission lock held. A mod's present callback must not run there. Up to
//! 3.9.0 no picture went behind a list while a mod had such a callback, and the
//! camera suite has one from the start on, opened or not: with frame generation
//! its players had no even pictures.
//!
//! So the pacer records the title's picture right behind the present of the
//! frame's last generated one (at 2x the only one), with the mod's call in it,
//! on the thread that always made that call. The injection, the pacer's timer
//! or the title's next present, whichever comes first, only sends it.
//!
//! What has to hold:
//! - The mod signals its own fences on the queue at its next call, for what it
//!   recorded at the last one: between two calls the first list is sent, or it is
//!   never sent and the mod hears so. There is one [`Slot`], and it is emptied
//!   before anything else is recorded into a window buffer.
//! - The list writes one buffer of the window. It is sent only while that is the
//!   current one ([`Buffer`]).
//! - It names the frame's [`Pictures`], which stay out of the pool while the
//!   picture is in [`Presenting::waiting`], and there it stays until it is sent.
//!   Whoever empties `waiting` empties the slot too: [`Presenting::record_catch_up`]
//!   by showing a picture, [`take_for_resize`] by itself.
//! - A list that was recorded is run even if its picture is not shown any more: it
//!   can hold the one upload of the layer's menu. Only where its buffer is gone, or
//!   the device, it is not.
//! - The injection never calls a mod: with nothing recorded it leaves the picture to
//!   the pacer, which shows it at once ([`Presenting::mod_still_to_be_called`]).
//!
//! Everything is under [`SWAP_PRESENT`] and [`PRESENTING`], as all recording is.

use super::*;

pub(super) static AHEAD: LiveSwitch = LiveSwitch::new_on(
    "XIAOHU_FG_EVEN_AHEAD", "VICTORY_FG_EVEN_AHEAD",
    "with a mod that looks at presents the title's picture is recorded ahead, so that it can go behind its list",
);

/// Whether a mod is told of presents. False without the host interface for mods.
pub(super) fn mods_look() -> bool {
    *xiaohu_core::mod_api::ENABLED && crate::host::mods_draw()
}

/// Whether pictures are recorded ahead. Not with Frame Warp, which turns a picture to the
/// newest camera as it is shown; and not while a mod makes a film, which goes on only once the
/// card is done with the picture before and would wait for half a frame more.
pub(super) fn on() -> bool {
    AHEAD.on() && !crate::framewarp::asked() && !xiaohu_core::mod_api::picture_filmed()
}

/// Whether a picture may go behind a list as far as mods are concerned. `on` is asked only
/// with one there.
pub(super) fn may_inject(mods_look: bool, on: impl FnOnce() -> bool) -> bool {
    !mods_look || on()
}

/// The window's buffer a list was recorded for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Buffer {
    chain: usize,
    index: u32,
    size: [u32; 2],
    format: i32,
    /// What the mod was told of the window's colours (HDR on or off).
    colours: u32,
}

impl Buffer {
    /// The same buffer, whatever it is shown as.
    fn is(&self, other: &Buffer) -> bool {
        Buffer { colours: 0, ..*self } == Buffer { colours: 0, ..*other }
    }
}

/// The title's picture a list shows: by its frame too, as later frames use the same
/// [`Pictures`] again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Picture {
    frame: u64,
    pictures: usize,
}

impl Picture {
    fn of(pictures: &Arc<Pictures>) -> Self {
        Picture { frame: pictures.title_frame.load(Relaxed), pictures: Arc::as_ptr(pictures) as usize }
    }
}

/// The picture that is to be shown next, if it is the title's own.
#[derive(Clone, Copy, Debug)]
struct Next {
    batch_id: u64,
    /// It waits for a list.
    behind_list: bool,
    /// Its time has come already.
    due: bool,
}

/// What [`Slot::take`] found.
#[derive(Debug, PartialEq, Eq)]
enum Found<L> {
    Nothing,
    /// The list of the picture to be shown.
    Its(L),
    /// Another picture's, for the buffer that is still the current one: it is run and not
    /// shown, and what is recorded next covers it.
    Older(L),
    /// One for a buffer that is not the current one any more: it cannot run.
    Lost(L),
}

/// The one list recorded ahead.
pub(super) struct Slot<L> {
    list: Option<(Picture, Buffer, L)>,
    /// The frame that was tried last: once each.
    tried: u64,
}

impl<L> Slot<L> {
    pub(super) const fn new() -> Self {
        Self { list: None, tried: 0 }
    }

    fn wants(&self, next: Next) -> bool {
        self.list.is_none() && next.behind_list && !next.due && next.batch_id != self.tried
    }

    fn put(&mut self, picture: Picture, buffer: Buffer, list: L) {
        debug_assert!(self.list.is_none(), "one at a time");
        self.list = Some((picture, buffer, list));
    }

    fn holds(&self, picture: Picture, now: Buffer) -> bool {
        self.list.as_ref().is_some_and(|(of, buffer, _)| (*of, *buffer) == (picture, now))
    }

    /// Empties it before `picture` (none: one that is never recorded ahead) is recorded or
    /// sent for the buffer `now`.
    fn take(&mut self, picture: Option<Picture>, now: Buffer) -> Found<L> {
        match self.list.take() {
            None => Found::Nothing,
            Some((of, buffer, list)) if Some(of) == picture && buffer == now => Found::Its(list),
            Some((_, buffer, list)) if buffer.is(&now) => Found::Older(list),
            Some((_, _, list)) => Found::Lost(list),
        }
    }
}

/// What goes with a list that shows a picture, until the list has been sent.
pub(super) struct Took {
    pub(super) frame: u64,
    /// The mod is told when the list has been sent, and when it has run.
    pub(super) ticket: Option<crate::host::FrameTicket>,
    pub(super) readbacks: [Option<crate::capture::AsyncReadback<'static>>; 2],
    pub(super) warped: Option<Box<dyn std::any::Any + Send>>,
    /// The buffers of the layer's own panels.
    pub(super) panel: Option<Box<dyn std::any::Any + Send>>,
}

/// A closed list that shows the title's picture, not sent yet. Dropped, it never is, and the
/// mod hears so.
pub(super) struct Recorded {
    own: Option<OwnList>,
    took: Option<Took>,
    pictures: Arc<Pictures>,
    fence: ID3D12Fence,
    shows_only: bool,
}

impl Drop for Recorded {
    fn drop(&mut self) {
        if let Some(own) = self.own.as_mut() {
            own.zones.not_sent();
        }
        if let Some(took) = self.took.take() {
            LOST.fetch_add(1, Relaxed);
            if let Some(ticket) = took.ticket
                && let Some(host) = crate::host::host()
            {
                host.mod_submitted(ticket, took.frame, &self.fence, 0, false);
            }
        }
    }
}

impl Presenting {
    /// The buffer the next present shows. Under [`SWAP_PRESENT`].
    fn buffer_now(&self) -> Buffer {
        let (size, format) = self.window;
        let chain = self.swap_chain.as_raw() as usize;
        Buffer {
            chain,
            // SAFETY: our swap chain (serialized by `SWAP_PRESENT`).
            index: unsafe { self.swap_chain.GetCurrentBackBufferIndex() },
            size,
            format: format.0,
            colours: crate::hdr::mod_color_space(chain),
        }
    }

    /// Whether the picture to be shown next is to be recorded now.
    pub(super) fn wants_ahead(&self) -> bool {
        self.even_show.on
            && self.waiting.front().is_some_and(|w| {
                w.shown == Shown::Kept
                    && self.ahead.wants(Next {
                        batch_id: w.batch_id,
                        behind_list: self.even_show.waits_for_own_list(w.batch_id, w.place()),
                        due: w.at <= Instant::now(),
                    })
            })
            && mods_look()
            && on()
    }

    /// Records it, with the mod's call, if it is [wanted](Self::wants_ahead). The pacer's
    /// alone, under [`SWAP_PRESENT`], behind the present before it: the current buffer is its.
    pub(super) fn record_ahead(&mut self, host: &Host) {
        if !self.wants_ahead() {
            return;
        }
        let Some((batch_id, pictures)) = self.waiting.front().map(|w| (w.batch_id, w.pictures.clone())) else { return };
        self.ahead.tried = batch_id;
        // One that is saved goes the usual way. (The second cannot be: the generated picture
        // before it has taken them back.)
        if held(&pictures.capture).is_some() || pictures.with_compute.load(Relaxed) {
            return;
        }
        let began = Instant::now();
        let _ = self.record_show::<true>(host, &pictures, Shown::Kept, None, true);
        if self.ahead.list.is_some() {
            let took_us = began.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
            RECORDED.fetch_add(1, Relaxed);
            TOOK_US.fetch_add(took_us, Relaxed);
            LONGEST_US.fetch_max(took_us, Relaxed);
        }
    }

    /// Whether showing the picture in front would call a mod: never from the injection.
    pub(super) fn mod_still_to_be_called(&self) -> bool {
        mods_look()
            && self
                .waiting
                .front()
                .is_some_and(|w| w.shown == Shown::Kept && !self.ahead.holds(Picture::of(&w.pictures), self.buffer_now()))
    }

    /// Records into a list of ours that is not sent yet and is no other's meanwhile.
    pub(super) fn record_aside<'a, 'frame: 'a>(
        &mut self,
        host: &Host,
        name: &'static str,
        record: impl FnOnce(&ID3D12GraphicsCommandList, &crate::cardzones::OwnerLanded) -> Option<crate::reflex::FrameWork<'a, 'frame>>,
    ) -> Option<OwnList> {
        let index = self.free_list(host)?;
        let mut own = self.lists.swap_remove(index);
        match own.record(host, name, record) {
            Ok(_) => Some(own),
            Err(e) => {
                // (The list goes: it may still be open.)
                own.zones.not_sent();
                tracing::warn!(error = %e, "frame generation: a list of ours could not be recorded ahead");
                None
            }
        }
    }

    pub(super) fn keep_ahead(&mut self, pictures: &Arc<Pictures>, own: OwnList, took: Took, shows_only: bool) {
        let list = Recorded {
            own: Some(own),
            took: Some(took),
            pictures: pictures.clone(),
            fence: self.fence.clone(),
            shows_only,
        };
        let buffer = self.buffer_now();
        self.ahead.put(Picture::of(pictures), buffer, list);
    }

    /// The list of `shown` of `pictures`, if it was recorded ahead. One of another picture
    /// is put away first.
    pub(super) fn take_ahead(&mut self, host: &Host, pictures: &Arc<Pictures>, shown: Shown) -> Option<Recorded> {
        self.ahead.list.as_ref()?;
        let now = self.buffer_now();
        match self.ahead.take((shown == Shown::Kept).then(|| Picture::of(pictures)), now) {
            Found::Its(list) => return Some(list),
            Found::Older(list) => {
                UNSHOWN.fetch_add(1, Relaxed);
                self.run_ahead(host, list, None);
            }
            Found::Nothing | Found::Lost(_) => {}
        }
        None
    }

    /// Before the window's buffers are made again: nothing of ours is left to be sent. Under
    /// [`SWAP_PRESENT`].
    pub(super) fn put_ahead_away(&mut self) {
        if self.ahead.list.is_none() {
            return;
        }
        let now = self.buffer_now();
        if let Found::Its(list) | Found::Older(list) = self.ahead.take(None, now)
            && let Some(host) = crate::host::host()
        {
            UNSHOWN.fetch_add(1, Relaxed);
            self.run_ahead(host, list, None);
        }
    }

    /// Sends a list recorded ahead. False: it did not go.
    pub(super) fn run_ahead(
        &mut self,
        host: &Host,
        mut list: Recorded,
        reflex: Option<crate::reflex::FrameWork<'_, '_>>,
    ) -> bool {
        // SAFETY: our fence.
        let finished = unsafe { self.fence.GetCompletedValue() };
        if fence_device_removed(finished) {
            return false;
        }
        let_go_finished(&mut self.retiring, finished);
        self.land();
        beside::behind(host);
        let (Some(mut own), Some(took)) = (list.own.take(), list.took.take()) else { return false };
        own.zones.goes_now(host);
        let ran = match own.send(host, &self.fence, self.sent + 1, list.shows_only, reflex) {
            Ok(()) => {
                self.sent += 1;
                own.sent = self.sent;
                true
            }
            Err(e) => {
                own.zones.not_sent();
                tracing::warn!(error = %e, "frame generation: a list recorded ahead did not run");
                false
            }
        };
        self.lists.push(own);
        let pictures = list.pictures.clone();
        self.showed(host, &pictures, took, ran);
        ran
    }

    /// Behind the sending of a list that shows a picture (`ran`: it went): who waits for it
    /// is told, and what it names is kept until it has run.
    pub(super) fn showed(&mut self, host: &Host, pictures: &Arc<Pictures>, took: Took, ran: bool) {
        if ran {
            pictures.with_compute.store(false, Relaxed);
        }
        if let Some(ticket) = took.ticket {
            host.mod_submitted(ticket, took.frame, &self.fence, self.sent, ran);
        }
        if ran {
            for readback in took.readbacks.into_iter().flatten() {
                readback.submit(&self.fence, self.sent);
            }
            self.retire(Box::new(pictures.clone()));
            if let Some(keep) = took.warped {
                self.retire(keep);
            }
        }
        if let Some(panel) = took.panel {
            // Until that list has run (or at once, if it did not).
            self.retire(panel);
        }
    }
}

static RECORDED: AtomicU64 = AtomicU64::new(0);
static TOOK_US: AtomicU64 = AtomicU64::new(0);
static LONGEST_US: AtomicU64 = AtomicU64::new(0);
/// Lists whose picture was not shown any more, run all the same.
static UNSHOWN: AtomicU64 = AtomicU64::new(0);
/// Lists that could not run any more.
static LOST: AtomicU64 = AtomicU64::new(0);
/// Pictures whose list came with nothing recorded: shown by the pacer, at once.
static LEFT: AtomicU64 = AtomicU64::new(0);

pub(super) fn left_to_pacer() {
    LEFT.fetch_add(1, Relaxed);
}

/// With the even-show statistics, where a mod looks at presents.
pub(super) fn report() {
    let [recorded, took_us, longest_us, unshown, lost, left] =
        [&RECORDED, &TOOK_US, &LONGEST_US, &UNSHOWN, &LOST, &LEFT].map(|n| n.swap(0, Relaxed));
    if recorded + unshown + lost + left != 0 {
        tracing::info!(
            recorded,
            mean_us = took_us / recorded.max(1),
            longest_us,
            left_to_the_pacer = left,
            not_shown = unshown,
            not_sent = lost,
            "frame generation: the title's picture recorded ahead, with what a mod draws (XIAOHU_FG_EVEN_AHEAD)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    const NOW: Buffer = Buffer { chain: 1, index: 0, size: [2560, 1440], format: 24, colours: 0 };
    const NEXT: Next = Next { batch_id: 7, behind_list: true, due: false };

    fn picture(frame: u64, pictures: usize) -> Picture {
        Picture { frame, pictures }
    }

    #[test]
    fn without_a_mod_nothing_is_asked_and_nothing_changes() {
        assert!(may_inject(false, || panic!("the switch is a mod's")));
        assert!(may_inject(true, || true));
        assert!(!may_inject(true, || false), "3.9.0's way");
    }

    #[test]
    fn a_picture_is_recorded_once_and_only_where_a_list_is_waited_for() {
        let mut slot = Slot::new();
        assert!(slot.wants(NEXT));
        assert!(!slot.wants(Next { behind_list: false, ..NEXT }), "by its time: recorded then");
        assert!(!slot.wants(Next { due: true, ..NEXT }), "shown at once");
        slot.put(picture(1, 1), NOW, ());
        assert!(!slot.wants(Next { batch_id: 8, ..NEXT }), "one at a time");
        assert_eq!(slot.take(Some(picture(1, 1)), NOW), Found::Its(()));
        slot.tried = 7;
        assert!(!slot.wants(NEXT), "no second try where the first failed");
        assert!(slot.wants(Next { batch_id: 8, ..NEXT }));
    }

    #[test]
    fn a_list_goes_with_its_picture_and_its_buffer_alone() {
        let after = |picture_now: Option<Picture>, now: Buffer| {
            let mut slot = Slot::new();
            slot.put(picture(5, 1), NOW, ());
            assert_eq!(slot.holds(picture(5, 1), now), now == NOW);
            let found = slot.take(picture_now, now);
            assert_eq!(slot.take(picture_now, now), Found::Nothing, "empty whatever was found");
            found
        };
        let own = Some(picture(5, 1));
        assert_eq!(after(own, NOW), Found::Its(()));
        // A generated picture, a newer frame's, and the same pictures used for a newer frame.
        for other in [None, Some(picture(6, 2)), Some(picture(6, 1))] {
            assert_eq!(after(other, NOW), Found::Older(()), "{other:?}");
        }
        // HDR switched: recorded anew over it.
        assert_eq!(after(own, Buffer { colours: 12, ..NOW }), Found::Older(()));
        // Another buffer, chain, size or format: the list names what is not there any more.
        for gone in [
            Buffer { index: 1, ..NOW },
            Buffer { chain: 2, ..NOW },
            Buffer { size: [1920, 1080], ..NOW },
            Buffer { format: 10, ..NOW },
        ] {
            assert_eq!(after(own, gone), Found::Lost(()), "{gone:?}");
        }
    }

    /// What a mod relies on, as the camera suite's overlay does: at each call the list of the
    /// call before has gone to the queue or never will.
    #[derive(Default)]
    struct Mod {
        open: Option<u64>,
        calls: Vec<u64>,
        sent: Vec<u64>,
        never: Vec<u64>,
    }

    struct List(u64, Rc<RefCell<Mod>>, bool);

    impl List {
        fn record(frame: u64, of: &Rc<RefCell<Mod>>) -> Self {
            let mut m = of.borrow_mut();
            assert_eq!(m.open, None, "called for {frame} with a list still to be sent");
            m.open = Some(frame);
            m.calls.push(frame);
            List(frame, of.clone(), false)
        }

        fn send(mut self) {
            self.2 = true;
            let mut m = self.1.borrow_mut();
            assert_eq!(m.open.take(), Some(self.0));
            m.sent.push(self.0);
        }
    }

    impl Drop for List {
        fn drop(&mut self) {
            if !self.2 {
                let mut m = self.1.borrow_mut();
                m.open = None;
                m.never.push(self.0);
            }
        }
    }

    /// A window with its buffers, the pictures that wait and the slot, moved as the threads
    /// move them, in any order.
    struct Play {
        slot: Slot<List>,
        waiting: VecDeque<(u64, Picture)>,
        now: Buffer,
        of: Rc<RefCell<Mod>>,
        shown: Vec<u64>,
    }

    impl Play {
        fn put_away(&mut self, picture: Option<Picture>) -> Option<List> {
            match self.slot.take(picture, self.now) {
                Found::Its(list) => return Some(list),
                Found::Older(list) => list.send(),
                Found::Nothing | Found::Lost(_) => {}
            }
            None
        }

        /// [`Presenting::record_show_from`] and the present behind it.
        fn show(&mut self, picture: Picture, by_injection: bool) {
            let calls = self.of.borrow().calls.len();
            let list = self.put_away(Some(picture)).unwrap_or_else(|| List::record(picture.frame, &self.of));
            assert!(!by_injection || self.of.borrow().calls.len() == calls, "the injection called the mod");
            assert_eq!(list.0, picture.frame, "another picture's list");
            list.send();
            self.present(picture.frame);
        }

        fn present(&mut self, frame: u64) {
            self.shown.push(frame);
            self.now.index = (self.now.index + 1) % 3;
        }
    }

    #[test]
    fn whoever_comes_first_a_mods_list_is_sent_before_its_next_call() {
        let mut injected = 0;
        for seed in 1..400u64 {
            let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let mut dice = move |n: u64| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x % n
            };
            let of = Rc::new(RefCell::new(Mod::default()));
            let mut p =
                Play { slot: Slot::new(), waiting: VecDeque::new(), now: NOW, of: of.clone(), shown: Vec::new() };
            let mut frame = 0;
            for _ in 0..200 {
                match dice(12) {
                    // The title's present: at most two frames wait, else the newest is shown at once.
                    0..=2 => {
                        if p.waiting.len() == 2 {
                            let (_, newest) = p.waiting.drain(..).next_back().unwrap();
                            p.show(newest, false);
                        }
                        frame += 1;
                        // (Two sets of pictures, used by turns.)
                        p.waiting.push_back((frame, picture(frame, (frame % 2) as usize)));
                    }
                    // The pacer behind a generated picture's present.
                    3..=6 => {
                        if let Some(&(batch_id, picture)) = p.waiting.front()
                            && p.slot.wants(Next { batch_id, behind_list: dice(5) != 0, due: dice(8) == 0 })
                        {
                            p.slot.tried = batch_id;
                            if dice(10) != 0 {
                                let list = List::record(picture.frame, &p.of);
                                p.slot.put(picture, p.now, list);
                            }
                        }
                    }
                    // The list comes: sent if it was recorded, else left to the pacer.
                    7 | 8 => {
                        if let Some(&(_, picture)) = p.waiting.front()
                            && p.slot.holds(picture, p.now)
                        {
                            p.waiting.pop_front();
                            p.show(picture, true);
                            injected += 1;
                        }
                    }
                    // The pacer's timer.
                    9 => {
                        if let Some((_, picture)) = p.waiting.pop_front() {
                            p.show(picture, false);
                        }
                    }
                    // Generation steps aside: the newest is shown, then the title's picture by
                    // the host itself, with a call of its own.
                    10 => {
                        let newest = p.waiting.drain(..).next_back();
                        if let Some((_, newest)) = newest {
                            p.show(newest, false);
                        }
                        assert!(p.slot.list.is_none(), "nothing waits, nothing is recorded");
                        frame += 1;
                        List::record(frame, &p.of).send();
                        p.present(frame);
                    }
                    // HDR switched, or the buffers or the chain made anew.
                    _ => {
                        if dice(3) == 0 {
                            p.now.colours ^= 12;
                        } else {
                            assert!(p.put_away(None).is_none());
                            p.waiting.clear();
                            let (chain, wide) = (p.now.chain + dice(2) as usize, 1000 + dice(9) as u32);
                            p.now = Buffer { chain, index: 0, size: [wide, 720], ..p.now };
                        }
                    }
                }
                assert_eq!(p.slot.list.is_some(), of.borrow().open.is_some());
                assert!(p.slot.list.is_none() || !p.waiting.is_empty(), "a list whose picture is gone");
            }
            drop(p.slot);
            let m = of.borrow();
            assert!(p.shown.windows(2).all(|w| w[0] < w[1]), "out of order or twice: {:?}", p.shown);
            assert_eq!(m.calls.len(), m.sent.len() + m.never.len());
            assert!(m.never.len() <= 1, "only what the end left: {:?}", m.never);
        }
        assert!(injected > 1000, "the play hardly tries the injection: {injected}");
    }
}
