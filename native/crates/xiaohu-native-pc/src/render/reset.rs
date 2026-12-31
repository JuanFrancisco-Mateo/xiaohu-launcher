//! What goes before the new pictures are made, when the player changes the size or a preset (`docs/PC_RENDER.md`, "A change of size").
//!
//! The engine gives all its pictures up and makes others in one frame. [`Textures::make_room`](super::textures) waits for the card then, and lets the old ones go
//! first. But that is not all there is of the old size: DLSS's features and AMD's contexts wait five seconds for lists that may still use them, as do the
//! pictures we give them, generated pictures keep theirs until the first new one is made, and textures nobody shows lie there by the gigabyte. With the new ones
//! beside all that, a card of 16 GB had 16.6 GB on it for a moment (a player's log, 28 Dec 2026, 3840x2160): Windows moved 2.3 GB out, and the frame took five
//! seconds and the next seventeen a tenth of one each.
//!
//! So all of it goes at the first of those waits, which says that the card is through with every list that was ever begun and that none is begun meanwhile
//! ([`Lists::still`](super::submit)). Only then is anything taken here, and only what can be had without waiting for a lock: whoever has one may stand behind
//! that very wait. What was taken is let go of after it.
//!
//! `XIAOHU_NATIVE_PC_RENDER_RESET_ROOM=0`: as before.
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use super::{card, dlss, generate, handles, hudless, rr, sharpen, smooth};

/// A reset that has not come to its pictures after so long is over, or was none.
const LONGEST: Duration = Duration::from_secs(20);

fn is_wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::system::ram::on("XIAOHU_NATIVE_PC_RENDER_RESET_ROOM"))
}

/// A reset nothing went for yet, and when it began.
struct Due(Option<Instant>);

impl Due {
    /// Whether this wait for the card is the first of it. (Once.)
    fn takes(&mut self, now: Instant) -> Option<Instant> {
        self.0.take().filter(|began| now.saturating_duration_since(*began) < LONGEST)
    }
}

static DUE: Mutex<Due> = Mutex::new(Due(None));

fn due() -> MutexGuard<'static, Due> {
    DUE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The engine's reset begins.
pub(super) fn begins() {
    if is_wanted() {
        due().0 = Some(Instant::now());
    }
}

/// Whether this wait for the card is the first of a reset: when that began. (Once: who gets it sees to it, or gives it back to [`again`].)
pub(super) fn is_due() -> Option<Instant> {
    due().takes(Instant::now())
}

/// Nothing came of that wait: the next one will do. (Another reset may have begun meanwhile.)
pub(super) fn again(began: Instant) {
    due().0.get_or_insert(began);
}

/// What of ours a lock is not had for at once stays: it goes as it always did. (Never waited for: see the module.)
pub(super) fn at_once<T, R>(of: &'static Mutex<T>, take: impl FnOnce(&mut T) -> R) -> Option<R> {
    match of.try_lock() {
        Ok(mut all) => Some(take(&mut all)),
        Err(TryLockError::Poisoned(all)) => Some(take(&mut all.into_inner())),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// What was taken while the card had nothing to do, and nobody began a list.
#[derive(Default)]
pub(super) struct Old {
    upscalers: dlss::Old,
    /// What we give them, and what we make of what they give.
    pictures: Vec<ID3D12Resource>,
    /// (Generated pictures that are on their way have it themselves.)
    copies: Vec<std::sync::Arc<generate::Copies>>,
}

/// Takes it. Only while the card is through with every list there was, and none is begun ([`Lists::still`](super::submit)).
pub(super) fn takes() -> Old {
    super::reflection_depth::reset();
    // (Without the upscalers' own books nothing is taken: they would name pictures that are gone.)
    let Some(upscalers) = dlss::takes() else { return Old::default() };
    let pictures = [rr::takes(), sharpen::takes(), smooth::takes(), hudless::takes()].concat();
    Old { upscalers, pictures, copies: generate::takes() }
}

/// What the thread that shows pictures has besides ([`Screen::makes_room`](super::screen)).
static SCREEN: OnceLock<Box<dyn Fn() -> bool + Send + Sync>> = OnceLock::new();

pub(super) fn screen_is(makes_room: Box<dyn Fn() -> bool + Send + Sync>) {
    let _ = SCREEN.set(makes_room);
}

impl Old {
    /// Lets go of it, of the textures nobody shows, and of what generated pictures have. (Behind the wait: lists may be begun again.)
    pub(super) fn goes(self) {
        let began = Instant::now();
        let before = card::memory_used();
        let Old { upscalers, pictures, copies } = self;
        let [dlss, fsr] = upscalers.count();
        let (ours, copied) = (pictures.len(), copies.len());
        upscalers.goes();
        drop((pictures, copies));
        let screen = SCREEN.get().is_some_and(|makes_room| makes_room());
        let kept = handles::files().map_or(0, |files| files.makes_room());
        generate::tries_again();
        let after = card::memory_used();
        let mib = |all: Option<[u64; 2]>| all.map_or(0, |[used, _]| used >> 20);
        tracing::info!(
            "PC renderer: a change of size: before the new pictures are made {dlss} features of DLSS's went, {fsr} of FSR's, {ours} pictures of ours for them, {copied} \
             copies{}, and {} MiB of textures nobody shows: {} -> {} MiB on the card, in {:.1} ms",
            if screen { ", the generated pictures" } else { "" },
            kept >> 20,
            mib(before),
            mib(after),
            began.elapsed().as_secs_f32() * 1e3
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_due_once_for_each_reset() {
        let now = Instant::now();
        let mut due = Due(None);
        assert!(due.takes(now).is_none());
        due.0 = Some(now);
        assert_eq!((due.takes(now), due.takes(now)), (Some(now), None));
        // One that never came to its pictures.
        due.0 = Some(now);
        assert!(due.takes(now + LONGEST).is_none() && due.0.is_none());
    }

    #[test]
    fn nobody_waits_for_a_lock() {
        static OF: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let held = OF.lock().unwrap();
        std::thread::scope(|s| assert_eq!(s.spawn(|| at_once(&OF, std::mem::take)).join().unwrap(), None));
        drop(held);
        OF.lock().unwrap().push(7);
        assert_eq!((at_once(&OF, std::mem::take), at_once(&OF, std::mem::take)), (Some(vec![7]), Some(Vec::new())));
    }
}
