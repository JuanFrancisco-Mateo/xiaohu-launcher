//! The window with generated pictures between the engine's ([`generate`]). A part of [`super`]: it shares the window's lock.
//!
//! The pictures are made of the engine's without the interface, which is copied beside it (the engine draws into its own again before the last of
//! a frame's pictures is shown) and laid over each. A thread of ours shows them, the engine's own last, at even steps from when the card has made them.
//! Each is drawn into the window's buffer as soon as the one before is shown, and only handed over when its time comes: the card does not leave a long
//! piece of work for a picture, and one that is drawn when it is to be seen comes late by what is left of that.
//! A frame that has nothing to be made of (a menu, a film, a load), or nothing before it, is shown as if there were none of this.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Weak};
use std::time::Duration;

use super::super::dlssg::{self, For};
use super::super::even::Even;
use super::super::fg_times;
use super::super::fsr::generated as fsrg;
use super::super::generate::{self, Generator, Lie, Next, One, View};
use super::super::mvfg;
use super::super::world_icons::{self, Icons, Look};
use super::super::warp;
use super::*;
use crate::engine::parts;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

/// Failures one after the other until it is left alone.
const ENOUGH: u32 = 8;
/// Windows wakes a thread somewhat late: the end of a wait is not slept.
const AWAKE: Duration = Duration::from_micros(1200);

/// Ours for a frame, at home between lists.
struct Pictures {
    /// The last frame that took them, as [`Spare`] counts, and their bytes on the card.
    taken: AtomicU64,
    bytes: u64,
    real: ID3D12Resource,
    generated: Vec<ID3D12Resource>,
    over: Option<ID3D12Resource>,
    /// What moved in `over` since the frame before, once somebody looked ([`world_icons`]).
    moves: OnceLock<ID3D12Resource>,
    /// The signal of the window's queue behind the last list that reads them (nought: none).
    until: AtomicU64,
    of: ([u32; 2], DXGI_FORMAT, u32, Option<([u32; 2], DXGI_FORMAT)>),
}

impl Drop for Pictures {
    fn drop(&mut self) {
        super::FG_BYTES.fetch_sub(self.bytes.min(super::FG_BYTES.load(Relaxed)), Relaxed);
    }
}

/// So many frames in a row have to do without a set of pictures before it is one too many.
const SPARE_FOR: u64 = 600;
/// One that is wanted again so soon after it went came back too soon: the next has to lie idle four times as long, up to so many times.
const SOON_AGAIN: u64 = 3_600;
const LONGER: u32 = 2;

/// Which sets of pictures ([`Pictures`]) nobody takes any more. After a hitch three frames wait at once and the next needs a fourth set; that one stayed for as
/// long as pictures were generated, though the first that is free is always taken and the last ones lie there idle.
#[derive(Default)]
struct Spare {
    /// Frames that took pictures, counted.
    frame: u64,
    /// When the last one went, until one is made again; and how often in a row that was soon.
    went: Option<u64>,
    soon: u32,
    said: bool,
}

impl Spare {
    fn idle(&self, taken: u64) -> bool {
        self.frame.saturating_sub(taken) > SPARE_FOR << (2 * self.soon)
    }

    fn goes(&mut self) {
        self.went = Some(self.frame);
    }

    /// Another set had to be made.
    fn made(&mut self) {
        if let Some(went) = self.went.take() {
            self.soon = if self.frame - went < SOON_AGAIN { (self.soon + 1).min(LONGER) } else { 0 };
        }
    }
}

/// `XIAOHU_NATIVE_FG_SPARE_BACK=1`: sets of pictures nobody takes any more give their memory back. Off until a run has shown it; the log says once what it would give.
fn spare_goes() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::super::limit::in_set("XIAOHU_NATIVE_FG_SPARE_BACK"))
}

/// What a generator is made for: who it is, and marks of FSR's own and of ours.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Made {
    by: Generator,
    of: For,
    marks: u32,
}

enum Library {
    Dlss(dlssg::Feature),
    Fsr(fsrg::Generation),
    Mvfg(mvfg::Context),
}

/// A generator. It goes when the last list that used it has run: each keeps it until then.
struct Feature {
    library: Library,
    of: Made,
}

impl Feature {
    /// `list` is open.
    fn new(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, of: Made) -> Result<Feature, String> {
        let began = slow::more().then(Instant::now);
        let library = match of.by {
            Generator::Dlss => dlssg::Feature::new(list, of.of).map(Library::Dlss),
            Generator::Fsr => fsrg::Generation::new(device, of.of, of.marks).map(Library::Fsr),
            Generator::Mvfg => mvfg::Context::new(device, of.of, of.marks).map(Library::Mvfg),
            Generator::Xess => Err("XeSS makes them at the present".into()),
        };
        if let Some(began) = began {
            slow::extra(slow::Extra::Generator, began.elapsed());
        }
        Ok(Feature { library: library?, of })
    }
}

/// What it takes to show a frame's pictures.
struct Frame {
    pictures: Arc<Pictures>,
    /// The signal behind the list that makes them ([`State::air`]).
    made: u64,
    canvas: Canvas,
    bright: bool,
    over_bright: bool,
    /// [`Pictures::moves`] is of this frame, which has so many generated ones.
    moved: Option<u32>,
    panes: Vec<Arc<Pane>>,
}

#[derive(Default)]
pub(super) struct Generated {
    each: u32,
    by: Option<Generator>,
    told: Option<(u32, Generator, Result<u32, String>)>,
    /// Those of the frames that wait, and those free for the next.
    pictures: Vec<Arc<Pictures>>,
    spare: Spare,
    feature: Option<Arc<Feature>>,
    refused: Option<Made>,
    failures: u32,
    /// When the engine showed the frame before.
    shown: Option<Instant>,
    /// The camera of the frame before, if pictures can be made between it and the next.
    earlier: Option<View>,
    resets: generate::Resets,
    fits: generate::Fits,
    icons: Icons,
    pace: generate::Pace<Arc<Frame>>,
    /// What the window's next buffer has already, and the signal behind the list that draws it.
    drawn: Option<(Arc<Frame>, One, u64)>,
    wake: Arc<Condvar>,
    paced: bool,
    made: u64,
    /// The first to a frame of so many were spoken of.
    first: u32,
    /// How long the card takes ([`fg_times`]): for the copies, for the pictures, for one picture's way into the window.
    copying: Option<fg_times::Part>,
    making: Option<fg_times::Part>,
    showing: Option<fg_times::Part>,
    /// How long the engine's thread takes to hand a frame over.
    hands: fg_times::Hands,
    /// The times of what is shown; none inside: they are not to be had.
    even: Option<Option<Even>>,
    /// The picture as neural rendering made it, of a frame that came to nothing here afterwards: it is shown as it is, and that works on it once.
    pub(super) worked: Option<(ID3D12Resource, DXGI_FORMAT)>,
}

impl Generated {
    pub(super) fn on(&self) -> bool {
        self.each > 0
    }

    /// The window's buffers and their queue are other ones from here on. (The card is through with all of the one before.)
    pub(super) fn anew(&mut self) {
        (self.even, self.drawn, self.showing) = (None, None, None);
        self.pictures.iter().for_each(|p| p.until.store(0, Relaxed));
    }

    /// Everything is made anew in another size: what is there for the old one goes, once the card is through with it. (Frames that wait for their time have their
    /// pictures still.) Whether there was something.
    pub(super) fn lets_go(&mut self) -> bool {
        let was = self.feature.is_some() || !self.pictures.is_empty();
        (self.feature, self.pictures, self.earlier) = (None, Vec::new(), None);
        if was {
            super::super::guard::set_fg_live(false);
        }
        was
    }

    /// `who` makes them from here on. Whether that was another before, or nobody.
    fn is_by(&mut self, who: Generator) -> bool {
        if self.by.replace(who) == Some(who) {
            return false;
        }
        // (Lists that still use the other's have it.)
        (self.feature, self.refused, self.earlier, self.failures) = (None, None, None, 0);
        if who == Generator::Xess {
            // (Intel's has pictures of its own: ours would only lie on the card, some 110 MiB and more at 2560x1440, as long as it makes them. Frames that wait
            // have theirs. And made anew after it, they are told to the guard again.)
            self.pictures.clear();
        }
        true
    }

    /// The engine's thread handed a frame over: it stood so long at the screen's lock, and took so long in all.
    pub(super) fn handed(&mut self, stood: Duration, all: Duration) {
        if self.each > 0 && fg_times::wanted() && let Some(line) = self.hands.one(stood, all) {
            tracing::info!("{line}");
        }
    }

    #[cfg(test)]
    pub(super) fn gaps(&self) -> Vec<f64> {
        self.even.iter().flatten().flat_map(|even| even.gaps().to_vec()).collect()
    }

    #[cfg(test)]
    pub(super) fn late(&self) -> usize {
        self.even.iter().flatten().map(Even::late).sum()
    }

    #[cfg(test)]
    pub(super) fn made(&self) -> u64 {
        self.made
    }
}

/// Before new pictures are made the engine's queue waits for the window's, which may still show the ones before. For all it was given, or only for the last
/// list that reads the pictures that are written now ([`parts::FG_OWN_WAITS`]): those of the frames that wait are others.
///
/// The signal that is waited for: `all`, the window's queue was given so many; `until`, those pictures are read up to that one; `done`, it has come so far.
/// Nought: nothing is waited for. (Never one that is still to come: that list might wait for the engine's queue itself.)
fn awaited(own: bool, until: u64, all: u64, done: u64) -> u64 {
    if !own {
        return all;
    }
    Some(until.min(all)).filter(|&n| n > done).unwrap_or(0)
}

/// What the engine shows, for [`State::generates`].
pub(super) struct Engines<'a> {
    pub(super) picture: &'a Arc<Tex>,
    pub(super) bright: bool,
    pub(super) over: Option<&'a (Arc<Tex>, DXGI_FORMAT, bool)>,
    pub(super) size: [u32; 2],
    /// Where it lies in the window.
    pub(super) canvas: Canvas,
    pub(super) format: DXGI_FORMAT,
    pub(super) panes: &'a [Arc<Pane>],
}

/// Shows what waits, each at its time, for as long as there is a screen.
fn paces(screen: Weak<Mutex<State>>, wake: Arc<Condvar>) {
    /// How often the card is asked how far it is.
    const ASKS: Duration = Duration::from_micros(500);
    /// What is not slept of a wait even so: a fine timer wakes about that late.
    const LAST: Duration = Duration::from_micros(300);
    // ([`parts::FG_SLEEPS`].)
    // SAFETY: a plain creation; it stays as long as the program.
    let event = if parts::FG_SLEEPS.wanted() { unsafe { CreateEventW(None, false, false, None) }.ok() } else { None };
    // The signal at which the card sets it. (Asked for once: it would set it once for each time.)
    let mut told: Option<(ID3D12Fence, u64)> = None;
    while let Some(screen) = screen.upgrade() {
        let mut s = lock(&screen);
        let done = s.air.done();
        let event = event.filter(|_| parts::FG_SLEEPS.on());
        let now = Instant::now();
        let next = s.generated.pace.next(done, now);
        if !matches!(next, Next::Show(..)) && s.draws_ahead() {
            continue;
        }
        let sleeps = match next {
            Next::Nothing => Duration::from_millis(500),
            Next::Card => {
                let Some((event, n)) = event.zip(s.generated.pace.waits_for()) else {
                    drop(wake.wait_timeout(s, ASKS));
                    continue;
                };
                let fence = s.air.fence.clone();
                drop(s);
                // SAFETY: a live fence and an event of ours. (One that was meant for a wait before this only has it look once more.)
                unsafe {
                    if told.as_ref().is_none_or(|(of, at)| *of != fence || *at != n) {
                        told = fence.SetEventOnCompletion(n, event).is_ok().then_some((fence, n));
                    }
                    if told.is_some() {
                        let _ = WaitForSingleObject(event, 2);
                    } else {
                        std::thread::sleep(ASKS);
                    }
                }
                continue;
            }
            Next::At(at) => {
                let left = at.saturating_duration_since(now);
                if left <= AWAKE {
                    drop(s);
                    if let Some(sleeps) = left.checked_sub(LAST).filter(|_| event.is_some()) {
                        std::thread::sleep(sleeps);
                    }
                    while now.elapsed() < left {
                        std::thread::yield_now();
                    }
                    continue;
                }
                if s.generated.pace.makes() { ASKS.min(left - AWAKE) } else { left - AWAKE }
            }
            Next::Show(frame, one) => {
                if let Err(why) = s.put(&frame, one) {
                    // (The engine's own thread hands its frames over to this one, and hears of no failure here.)
                    ends_if_gone(&s.device, &format!("a generated frame: {why}"));
                    note(&mut s.whys, format!("a generated frame: {why}"));
                }
                continue;
            }
        };
        drop(wake.wait_timeout(s, sleeps));
    }
}

/// Records a copy of the first picture of `from`, which is at home, into `to`.
///
/// # Safety
/// An open list; both live until it has run, and `to` is to be copied into.
unsafe fn copy(list: &ID3D12GraphicsCommandList7, from: &ID3D12Resource, to: &ID3D12Resource) {
    let whole = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer nobody releases.
        pResource: unsafe { std::mem::transmute_copy(r) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    // SAFETY: the caller's.
    unsafe { list.CopyTextureRegion(&whole(to), 0, 0, 0, &whole(from), None) };
}

impl State {
    /// How many are made to each frame from here on; what changes is said, and what is not needed any more goes.
    pub(super) fn each(&mut self) -> u32 {
        generate::sweep();
        let now = generate::stands();
        let (count, who) = (now.0, now.1);
        let each = now.2.clone().unwrap_or(0);
        let g = &mut self.generated;
        if g.told.as_ref() != Some(&now) {
            match &now.2 {
                Ok(0) if g.told.is_some() => tracing::info!("frame generation: off"),
                Ok(0) => {}
                Ok(n) => {
                    let why = generate::reason().map_or(String::new(), |why| format!("; {why}"));
                    tracing::info!("frame generation: on, {}x by {who} ({}x was asked for{why})", n + 1, count + 1);
                }
                Err(why) => tracing::warn!("frame generation: off, {}x was asked for: {why}", count + 1),
            }
            g.told = Some(now);
        }
        let another = g.is_by(who);
        let mut changed = another;
        if another {
            generate::refused(false);
        }
        if each != g.each {
            g.each = each;
            g.earlier = None;
            changed = true;
            if each == 0 {
                // (Lists that still use them have them.)
                (g.pictures, g.feature, g.refused) = (Vec::new(), None, None);
                generate::refused(false);
                generate::let_go();
                super::super::guard::set_fg_live(false);
            } else {
                g.pictures.retain(|p| p.of.2 == each);
            }
        }
        // (The pictures may be the same ones as before, and what makes them takes more or less memory.)
        if let Some(like) = self.like.filter(|_| another) {
            self.note_like(super::super::guard::Like { dlss: who == Generator::Dlss, ..like });
        }
        if changed {
            self.lets_go_lists();
        }
        each
    }

    /// The thread that shows them, once there are any.
    pub(super) fn has_pacer(&mut self, of: &Arc<Mutex<State>>) {
        // (Intel's shows its own.)
        if self.generated.each == 0 || self.generated.paced || self.front.is_none() {
            return;
        }
        self.generated.paced = true;
        let (screen, wake) = (Arc::downgrade(of), self.generated.wake.clone());
        if let Err(e) = std::thread::Builder::new().name("pc-generated".into()).spawn(move || {
            // SAFETY: this thread's own priority.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
            paces(screen, wake);
        }) {
            generate::give_up(generate::stands().1, format!("no thread shows them: {e}"));
        }
    }

    /// Something is shown that is no turn's: the last frame that waits is shown now, and what was generated is left out.
    pub(super) fn catch_up(&mut self) -> Result<(), String> {
        let done = self.generated.pace.over().map_or(Ok(()), |frame| self.put(&frame, One::Real));
        // (What comes next goes into that buffer.)
        self.generated.drawn = None;
        done
    }

    /// Whether it failed for want of memory ([`generate::no_memory`]). What there is for generated pictures goes until it is tried again: the card needs it.
    /// (Lists on their way and frames that wait have theirs.)
    fn no_memory(&mut self, why: &str) -> bool {
        let is = generate::no_memory(why);
        if is {
            self.generated.lets_go();
            self.lets_go_lists();
        }
        is
    }

    /// Makes the pictures between the last frame and this one, and begins to show them. `false`: the frame is shown as it is. `plain`: it has to be.
    pub(super) fn generates(&mut self, of: &Engines, plain: bool) -> Result<bool, String> {
        if super::super::present_hook::hold_back_fg() {
            return Ok(false);
        }
        let each = self.each();
        if each == 0 || self.front.is_none() {
            return Ok(false);
        }
        // (Whatever ends this early leaves the next frame without one before it.)
        let earlier = self.generated.earlier.take();
        let now = Instant::now();
        // (How long the frame took, for AMD's.)
        let milliseconds = self.generated.shown.replace(now).map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f32() * 1000.0);
        if earlier.is_none() && let Some(Some(even)) = &mut self.generated.even {
            even.anew();
        }
        let taken = generate::take();
        if generate::waits_for_memory() {
            if self.generated.lets_go() {
                self.lets_go_lists();
            }
            return Ok(false);
        }
        let Some((inputs, view)) = taken.filter(|_| !plain).and_then(|i| i.view.map(|view| (i, view))) else { return Ok(false) };
        let by = self.generated.by.unwrap_or(Generator::Dlss);
        if by == Generator::Mvfg && !mvfg::ready(&self.device) {
            mvfg::waits();
            return Ok(false);
        }
        let bright = of.format == DXGI_FORMAT_R16G16B16A16_FLOAT || of.bright && self.chain.as_ref().is_some_and(|c| c.white > 0.0);
        let made_for = Made {
            by,
            of: For { size: of.size, format: of.format, render: inputs.said.render },
            marks: match by {
                Generator::Fsr => fsrg::marks(&inputs.said, of.format, bright),
                Generator::Mvfg => mvfg::marks(&inputs.said),
                _ => 0,
            },
        };
        if self.generated.refused == Some(made_for) {
            generate::refused(true);
            return Ok(false);
        }
        let pictures = match self.pictures(of, each) {
            Ok(pictures) => pictures,
            Err(why) => {
                if !self.no_memory(&why) {
                    generate::give_up(by, why);
                }
                return Ok(false);
            }
        };
        // (The textures are there for as many as are asked for.)
        let makes = self.generated.fits.now(each, self.generated.pace.every());
        if let Some(Some(even)) = &mut self.generated.even {
            even.to_each(makes);
        }
        let takes = generate::resets(by);
        let resets = &mut self.generated.resets;
        let ours = resets.one(now, inputs.said.reset, earlier.as_ref(), &view) && takes;
        if let Some(line) = resets.line(now, takes) {
            tracing::info!("{line}");
        }
        let earlier = earlier.filter(|_| !ours);
        let reset = inputs.said.reset || earlier.is_none();
        let bright_white = self.chain.as_ref().filter(|_| of.bright).map(|c| c.white);
        let n = self.air.open(&self.device)?;
        let list = self.air.all[n].list.clone();
        if fg_times::wanted() && self.generated.copying.is_none() {
            self.generated.copying = fg_times::Part::new("a frame's copies and icons", &self.device, &self.queue).ok();
        }
        let begun = self.generated.copying.as_mut().and_then(|part| part.begins(&list));
        let allow_neural = super::super::neural::asked();
        if allow_neural {
            // SAFETY: an open direct list; the engine's picture rests at home and lives until the list has run.
            unsafe { super::super::layouts::lay_open(&list, of.picture, true) };
        }
        // SAFETY: an open list of ours; the engine's picture is at home (or opened to COMMON above) and kept with the list.
        let worked = unsafe { super::super::neural::over(&self.device, &list, &of.picture.resource, bright_white, allow_neural, &mut self.air.all[n].keeps) };
        if allow_neural {
            // SAFETY: as above.
            unsafe { super::super::layouts::lay_open(&list, of.picture, false) };
        }
        // (Neural rendering's has the format of the engine's, or a kin the card copies.)
        let copies: Vec<_> = std::iter::once((worked.as_ref().map_or(&of.picture.resource, |w| &w.0), &pictures.real)).chain(of.over.map(|o| &o.0.resource).zip(pictures.over.as_ref())).collect();
        let into: Vec<_> = copies.iter().map(|&(_, to)| to).collect();
        // SAFETY: an open list of ours; the engine's pictures are at home, as are ours, and all are kept with the list.
        unsafe {
            generate::turn(&list, &into, Lie::Home, Lie::CopiedInto);
            copies.iter().for_each(|(from, to)| copy(&list, from, to));
            if let Some(over) = pictures.over.as_ref().filter(|_| world_icons::marks::asked()) {
                world_icons::marks::record(&self.device, &list, over, self.fit(of), &view);
            }
            generate::turn(&list, &into, Lie::CopiedInto, Lie::Home);
        }
        let moved = self.icons(&list, of, &pictures, &view, earlier.as_ref(), reset, inputs.said.inverted).then_some(makes);
        let mut keeps = warp::Keeps::new();
        let turned = warp::Picture { texture: &pictures.real, size: of.size, format: of.format };
        let field = if by == Generator::Dlss {
            self.warp.before_generated(&self.device, &list, turned, &inputs, &view, reset, &mut keeps)
        } else {
            self.warp.stands_aside();
            None
        };
        if let Some(part) = &mut self.generated.copying {
            part.ends(&list, begun, self.air.n + 1, self.air.done());
        }
        let g = &mut self.generated;
        if fg_times::wanted() && g.making.is_none() {
            g.making = fg_times::Part::new("the pictures between", &self.device, &self.queue).ok();
        }
        let begun = g.making.as_mut().and_then(|part| part.begins(&list));
        let feature = match self.generated.feature.clone().filter(|f| f.of == made_for) {
            Some(feature) => Ok(feature),
            None => {
                // (One for other pictures goes before: both at once are some 900 MiB at 3840x2160. Where the card does not get through with it soon, its lists keep it.)
                if self.generated.feature.take().is_some() && self.air.settle_in(&self.queue, Duration::from_millis(500)).is_ok() {
                    self.air.lets_go();
                }
                Feature::new(&self.device, &list, made_for).map(Arc::new)
            }
        };
        let mut hudless_tex = None;
        let done = feature.as_ref().map_err(String::clone).and_then(|feature| {
            if !parts::FG_PASS.on() {
                return Ok(());
            }
            let field = field.as_ref().map(|f| &f.texture);
            let reads: Vec<_> = [&pictures.real, &inputs.copies.depth, &inputs.copies.vectors].into_iter().chain(field).collect();
            let writes: Vec<_> = pictures.generated[..makes as usize].iter().collect();
            let before = earlier.as_ref();
            let earlier = before.unwrap_or(&view);
            let (picture, into, inputs, view) = (&pictures.real, &pictures.generated[..makes as usize], &inputs, &view);
            // SAFETY: as above; the feature is kept with the list too.
            unsafe {
                match &feature.library {
                    Library::Dlss(feature) => {
                        generate::turn(&list, &reads, Lie::Home, Lie::Read);
                        generate::turn(&list, &writes, Lie::Home, Lie::Written);
                        let done = dlssg::Work { feature, picture, into, inputs, view, earlier, reset, bright, field }.record(&list);
                        generate::turn(&list, &writes, Lie::Written, Lie::Home);
                        generate::turn(&list, &reads, Lie::Read, Lie::Home);
                        done
                    }
                    Library::Fsr(feature) => {
                        hudless_tex = super::super::hudless::take_ready(of.picture.resource.as_raw() as usize);
                        let swap_chain = self.chain.as_ref().map_or(std::ptr::null_mut(), |c| c.swap.as_raw());
                        feature.record(&list, &fsrg::Work { swap_chain, picture, hudless: hudless_tex.as_ref(), into, inputs, view, earlier: before, milliseconds, reset, bright })
                    }
                    Library::Mvfg(context) => context.record(&list, &mvfg::Work { picture, into, inputs, reset }),
                }
            }
        });
        if let Some(part) = &mut self.generated.making {
            part.ends(&list, begun, self.air.n + 1, self.air.done());
        }
        let flight = &mut self.air.all[n];
        flight.pictures.extend(std::iter::once(of.picture).chain(of.over.map(|o| &o.0)).cloned());
        flight.keeps.push(Box::new((pictures.clone(), inputs.copies.clone(), feature.clone().ok(), hudless_tex)));
        flight.keeps.append(&mut keeps);
        if let Some(front) = &self.front {
            // (The pictures it writes may be those of a frame that is on its way to the window.)
            front.air.before(&self.queue, awaited(parts::FG_OWN_WAITS.on(), pictures.until.load(Relaxed), front.air.n, front.air.done()))?;
        }
        self.air.fly(n, &self.queue)?;
        super::super::lead::pictures(&self.air.fence, self.air.n);
        super::super::hold::sent(&self.air.fence, self.air.n, inputs.said.render);
        let g = &mut self.generated;
        g.worked = worked;
        match feature {
            Ok(feature) => g.feature = Some(feature),
            // (It is tried again: see below.)
            Err(why) if generate::is_for_memory(&why) => {}
            Err(_) => g.refused = Some(made_for),
        }
        generate::refused(g.refused == Some(made_for));
        let frame = Arc::new(Frame { pictures, made: self.air.n, canvas: of.canvas, bright: of.bright, over_bright: of.over.is_some_and(|o| o.2), moved, panes: of.panes.to_vec() });
        if let Err(why) = done {
            ends_if_gone(&self.device, &format!("a generated frame: {why}"));
            if self.no_memory(&why) {
                self.turn(frame, 0);
                return Ok(true);
            }
            let g = &mut self.generated;
            if field.is_some() {
                // (It may be what DLSS does not take: the next goes without.)
                self.warp.refuses(of.size);
            }
            g.failures += 1;
            if by == Generator::Dlss && dlssg::never(&why) || by == Generator::Mvfg && mvfg::never(&self.device) {
                // (Another goes on from the next frame, if one can.)
                generate::give_up(by, why.clone());
            } else if g.failures == ENOUGH {
                let help = if by == Generator::Dlss { " (`Get-NVIDIA-DLSS.cmd` fetches NVIDIA's newest nvngx_dlssg.dll: without it the driver takes an older one of its own)" } else { "" };
                generate::give_up(by, format!("{ENOUGH} failures one after the other, the last: {why}{help}"));
            }
            note(&mut self.whys, format!("a generated frame: {why}"));
            self.turn(frame, 0);
            return Ok(true);
        }
        g.failures = 0;
        g.earlier = Some(view);
        if reset {
            // (Between this and what was before there is nothing to be made: the engine's own is shown.)
            self.turn(frame, 0);
            return Ok(true);
        }
        if g.made == 0 || g.first != each {
            g.first = each;
            tracing::info!("frame generation: the first pictures are made: {}x by {by}, {:?}, interface {}", each + 1, made_for.of, if of.over.is_some() { "beside it" } else { "none or in the picture" });
        }
        g.made += u64::from(makes);
        self.turn(frame, makes);
        Ok(true)
    }

    /// How much of the picture's width the interface takes.
    fn fit(&self, of: &Engines) -> f32 {
        let own = of.over.map_or(of.canvas.picture, |(t, ..)| [t.title.width as u32, t.title.height]);
        (self.pass.wanted)().places(of.canvas.picture, own)[0]
    }

    /// Records which icons of the interface hang on the world, if the player wants to know. Whether [`Pictures::moves`] says it for this frame.
    #[allow(clippy::too_many_arguments)]
    fn icons(&mut self, list: &ID3D12GraphicsCommandList7, of: &Engines, pictures: &Pictures, view: &View, earlier: Option<&View>, reset: bool, inverted: bool) -> bool {
        let fit = self.fit(of);
        let icons = &mut self.generated.icons;
        let there = pictures.over.as_ref().zip(pictures.of.3).filter(|_| world_icons::on() && icons.ready(&self.device));
        let Some((over, (_, format))) = there else {
            icons.anew();
            return false;
        };
        if pictures.moves.get().is_none() {
            match world_icons::moves(&self.device) {
                Ok(moves) => _ = pictures.moves.set(moves),
                Err(why) => note(&mut self.whys, why),
            }
        }
        let Some(moves) = pictures.moves.get() else { return false };
        let to_earlier = generate::single(&view.to(earlier.unwrap_or(view)));
        let look = Look { over, format, fit, to_earlier, inverted, reset };
        // SAFETY: an open list of ours; the pictures are kept with it, and the icons' own stay as long as the window.
        unsafe { icons.record(&self.device, list, &look, moves) }
    }

    /// The frame waits for its time with so many generated pictures.
    fn turn(&mut self, frame: Arc<Frame>, each: u32) {
        let each = if parts::FG_SHOW.on() { each } else { 0 };
        // (Reflex counts the engine's frames: this is where one is handed over.)
        let marked = reflex::present_begin();
        super::super::lead::whole(marked);
        super::super::gaps::whole();
        let made = frame.made;
        self.generated.pace.plan(frame, each, made);
        if let Some([frames, pictures]) = self.generated.pace.left_out(Instant::now()) {
            tracing::info!("frame generation: left out for being late: {frames} frames whole, {pictures} generated pictures");
        }
        reflex::present_end(marked);
        self.generated.wake.notify_one();
    }

    fn pictures(&mut self, of: &Engines, each: u32) -> Result<Arc<Pictures>, String> {
        let over = of.over.map(|(t, format, _)| ([t.title.width as u32, t.title.height], *format));
        let key = (of.size, of.format, each, over);
        let g = &mut self.generated;
        g.pictures.retain(|p| p.of == key);
        g.spare.frame += 1;
        // (Only the last can be idle: the first that is free is taken. One a frame, and none that waits: that was taken a moment ago. No list has it any more either.)
        if let Some(last) = g.pictures.last().filter(|p| g.spare.idle(p.taken.load(Relaxed))) {
            let (all, mib) = (g.pictures.len(), last.bytes >> 20);
            if spare_goes() {
                g.pictures.pop();
                g.spare.goes();
                tracing::info!("frame generation: one of {all} frames' pictures lay idle and went, {mib} MiB");
            } else if !std::mem::replace(&mut g.spare.said, true) {
                tracing::info!("frame generation: one of {all} frames' pictures lies idle with {mib} MiB (XIAOHU_NATIVE_FG_SPARE_BACK=1 gives them back)");
            }
        }
        // (Of the frames that wait each has its own. What the card still has of one that waits no more is over before it writes there: [`Self::generates`].)
        let waits = |p: &Arc<Pictures>| g.pace.waiting().any(|frame| Arc::ptr_eq(&frame.pictures, p));
        if let Some(pictures) = g.pictures.iter().find(|p| !waits(p)) {
            pictures.taken.store(g.spare.frame, Relaxed);
            return Ok(pictures.clone());
        }
        let texture = |size, format, flags| generate::texture(&self.device, &generate::plain(size, format, flags));
        let texel = |format| if format == DXGI_FORMAT_R16G16B16A16_FLOAT { 8 } else { 4 };
        let pixels = |[width, height]: [u32; 2]| u64::from(width) * u64::from(height);
        let over_bytes = over.map_or(0, |(size, format)| pixels(size) * texel(format));
        let like = super::super::guard::Like { pixels: pixels(of.size), texel: texel(of.format), over: over_bytes, dlss: g.by == Some(Generator::Dlss) };
        self.like = Some(like);
        super::super::guard::they_are(like);
        let pic_bytes = like.pixels * like.texel * (1 + u64::from(each)) + over_bytes;
        let made = Arc::new(Pictures {
            taken: AtomicU64::new(self.generated.spare.frame),
            bytes: pic_bytes,
            real: texture(of.size, of.format, D3D12_RESOURCE_FLAG_NONE)?,
            generated: (0..each).map(|_| texture(of.size, of.format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)).collect::<Result<_, _>>()?,
            over: over.map(|(size, format)| texture(size, format, D3D12_RESOURCE_FLAG_NONE)).transpose()?,
            moves: OnceLock::new(),
            until: AtomicU64::new(0),
            of: key,
        });
        super::FG_BYTES.fetch_add(pic_bytes, Relaxed);
        self.generated.pictures.push(made.clone());
        self.generated.spare.made();
        super::super::guard::set_fg_live(true);
        Ok(made)
    }

    /// Draws what is shown next, if that is known and not done.
    fn draws_ahead(&mut self) -> bool {
        let Some((frame, one)) = self.generated.pace.ahead() else { return false };
        // (What was drawn may be of a frame that was left out since.)
        if self.generated.drawn.as_ref().is_some_and(|(of, which, _)| Arc::ptr_eq(of, &frame) && *which == one) {
            return false;
        }
        // (It is tried again when its time comes, and whoever does that says why it fails.)
        let Ok(until) = self.draw(&frame, one) else { return false };
        self.generated.drawn = Some((frame, one, until));
        true
    }

    /// One of a frame's pictures goes to the window.
    fn put(&mut self, frame: &Arc<Frame>, one: One) -> Result<(), String> {
        let until = self.lies_ready(frame, one)?;
        self.speaks_last()?;
        self.chain.as_ref().ok_or("there is no window")?.present(true)?;
        self.went(until, one);
        Ok(())
    }

    /// It lies in the window's next buffer, if not before then now. The signal behind the list that draws it.
    fn lies_ready(&mut self, frame: &Arc<Frame>, one: One) -> Result<u64, String> {
        match self.generated.drawn.take() {
            Some((of, which, until)) if Arc::ptr_eq(&of, frame) && which == one => Ok(until),
            _ => self.draw(frame, one),
        }
    }

    /// The picture was drawn as soon as the one before was shown, and the engine's queue was given lists since. An empty one makes the window's queue the last
    /// again, for who goes by that ([`super::super::present_hook::queue_last`]).
    fn speaks_last(&mut self) -> Result<(), String> {
        if !super::super::present_hook::queue_last() {
            return Ok(());
        }
        let Some(front) = &mut self.front else { return Ok(()) };
        let n = front.air.open(&self.device)?;
        front.air.fly(n, &front.queue)
    }

    /// It went to the window.
    fn went(&mut self, until: u64, one: One) {
        if let Some(Some(even)) = &mut self.generated.even {
            even.given(until);
        }
        frames::given(one != One::Real);
    }

    /// One of a frame's pictures goes into the window's next buffer, with what lies over it. The signal behind the list that does it.
    fn draw(&mut self, frame: &Frame, one: One) -> Result<u64, String> {
        let chain = self.chain.as_ref().ok_or("there is no window")?;
        let front = self.front.as_mut().ok_or("the window has no queue of its own")?;
        // SAFETY: a plain query.
        let (buffer, view) = chain.targets.get(unsafe { chain.swap.GetCurrentBackBufferIndex() } as usize).ok_or("the window has no buffers for now")?;
        let pictures = &frame.pictures;
        let texture = match one {
            One::Generated(i) => &pictures.generated[i],
            One::Real => &pictures.real,
        };
        let n = front.air.open(&self.device)?;
        let list = front.air.all[n].list.clone();
        if fg_times::wanted() && self.generated.showing.is_none() {
            self.generated.showing = fg_times::Part::new("one picture's way into the window", &self.device, &front.queue).ok();
        }
        let begun = self.generated.showing.as_mut().and_then(|part| part.begins(&list));
        let over = pictures.over.as_ref().zip(pictures.of.3).map(|(t, (_, format))| Part { texture: t, format, bright: frame.over_bright });
        let moved = match one {
            One::Generated(i) => frame.moved.zip(pictures.moves.get()).map(|(each, moves)| Moved { moves, way_back: world_icons::way_back(i, each) }),
            One::Real => None,
        };
        let laid = Laid { under: Part { texture, format: pictures.of.1, bright: frame.bright }, over, moved, white: chain.white };
        // SAFETY: an open list of ours; the buffer, our pictures (kept with the list) and the panels' sheets live until it has run.
        unsafe {
            barrier(&list, buffer, Use::Shown, Use::Target);
            self.pass.draw(&self.device, &list, n as u32, *view, frame.canvas, pictures.of.0, chain.format, &laid, true)?;
            for pane in &frame.panes {
                let sheet = Sheet::of(&mut self.sheets, &self.device, pane, front.air.fence.GetCompletedValue());
                if let Err(why) = sheet.and_then(|at| self.pass.lay(&self.device, &list, chain.format, pane, at, chain.white)) {
                    note(&mut self.whys, format!("a panel: {why}"));
                }
            }
            if let One::Generated(i) = one {
                // (Nothing, unless a test run writes them down.)
                world_icons::seen::made(&self.device, &list, pictures.over.as_ref(), buffer, i);
            }
            barrier(&list, buffer, Use::Target, Use::Shown);
        }
        let (until, done) = (front.air.n + 1, front.air.done());
        if let Some(part) = &mut self.generated.showing {
            part.ends(&list, begun, until, done);
        }
        let even = self.generated.even.get_or_insert_with(|| Even::new(&self.device, &front.queue).inspect_err(|e| tracing::warn!("frame generation: no times of its pictures: {e}")).ok());
        if let Some(even) = even {
            even.mark(&list, until, done);
        }
        front.air.all[n].keeps.push(Box::new(pictures.clone()));
        // (What makes them may not have run yet.)
        self.air.before(&front.queue, frame.made)?;
        front.air.fly(n, &front.queue)?;
        pictures.until.store(front.air.n, Relaxed);
        self.sheets.iter_mut().filter(|s| s.until == u64::MAX).for_each(|s| s.until = front.air.n);
        Ok(front.air.n)
    }
}

#[cfg(test)]
#[test]
fn our_pictures_go_when_intels_takes_over_and_with_no_other() {
    let Some(gpu) = super::super::testgpu::Gpu::get() else { return };
    let (size, format) = ([64, 32], DXGI_FORMAT_R8G8B8A8_UNORM);
    let texture = || generate::texture(&gpu.device, &generate::plain(size, format, D3D12_RESOURCE_FLAG_NONE)).unwrap();
    let pictures = || Arc::new(Pictures { taken: AtomicU64::new(0), bytes: 0, real: texture(), generated: vec![texture()], over: None, moves: OnceLock::new(), until: AtomicU64::new(0), of: (size, format, 1, None) });
    let mut g = Generated::default();
    assert!(g.is_by(Generator::Dlss) && !g.is_by(Generator::Dlss));
    let waits = pictures();
    g.pictures = vec![waits.clone(), pictures()];
    g.failures = 3;
    // Of the same size and number: the next one makes its own in them.
    assert!(g.is_by(Generator::Fsr) && g.is_by(Generator::Mvfg));
    assert_eq!((g.pictures.len(), g.failures), (2, 0));
    assert!(g.is_by(Generator::Xess) && g.pictures.is_empty());
    assert_eq!(Arc::strong_count(&waits), 1, "a frame that waits has its own");
    assert!(!g.is_by(Generator::Xess) && g.is_by(Generator::Dlss));
}

#[cfg(test)]
#[test]
fn the_engines_queue_waits_for_no_more_than_the_pictures_it_writes() {
    // As ever: for all the window's queue was given, or nothing where it was given nothing.
    assert_eq!([awaited(false, 3, 9, 9), awaited(false, 0, 0, 0)], [9, 0]);
    // For these pictures alone; not where the card is through with them, or nobody ever read them.
    assert_eq!([awaited(true, 7, 9, 6), awaited(true, 7, 9, 7), awaited(true, 0, 9, 2)], [7, 0, 0]);
    // Never for a signal nobody gave yet.
    assert_eq!(awaited(true, 12, 9, 6), 9);
}

#[cfg(test)]
#[test]
fn pictures_nobody_takes_go_and_stay_longer_once_they_were_missed() {
    let mut spare = Spare { frame: SPARE_FOR, ..Spare::default() };
    assert!(!spare.idle(0) && !spare.idle(SPARE_FOR));
    spare.frame += 1;
    assert!(spare.idle(0) && !spare.idle(1));
    // The first sets are no comeback.
    spare.made();
    assert_eq!(spare.soon, 0);
    // Missed soon after: four times as long, then sixteen, and no more than that.
    for (times, long) in [(1, 4), (2, 16), (2, 16)] {
        spare.goes();
        spare.frame += SOON_AGAIN - 1;
        spare.made();
        assert_eq!(spare.soon, times);
        let now = spare.frame;
        spare.frame += SPARE_FOR * long;
        assert!(!spare.idle(now));
        spare.frame += 1;
        assert!(spare.idle(now));
    }
    // Several made in a row are one comeback; and a late one begins anew.
    spare.made();
    assert_eq!(spare.soon, 2);
    spare.goes();
    spare.frame += SOON_AGAIN;
    spare.made();
    assert_eq!(spare.soon, 0);
}
