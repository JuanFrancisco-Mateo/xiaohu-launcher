//! Fewer draws that stand still for a pipeline (`XIAOHU_NATIVE_PC_RENDER_RELATIVES=1`; F1's row "Shorter shader waits (beta)", which is on where nobody
//! chose, but for a Radeon and Wine: `panels/f1/base/begin.rs`, `by_itself`).
//!
//! A pipeline has two forms: the usual one, and one that leaves out pixels of each four, with which the engine has things fade. A draw that wants one of them
//! waits for it, up to 0.2 s when Windows is slow with its file of them, though the other may lie there. On 29 Dec 2026 the longest frame of a drive
//! (194 ms) stood for 173 ms for the fading form of a piece of ground whose usual one had been made a minute and a half before. So:
//!
//! * **Something fades and that form is not there yet**: its usual form draws it, whole, until it is. Only in the world's own passes with colours
//!   ([`ahead::is_world_colour`]), which are drawn anew with each frame. Not where only depth is drawn: what the colours leave out behind that
//!   would be a hole with whatever lay there before.
//! * **Something is drawn whole and that form is not there, but the fading one is**: that draws it and leaves out nothing. It is the same picture (but for last
//!   bits, where a card has a form of its own). Not outside the world's own passes where a pixel program runs: the usual form has the depth test before it, the
//!   other behind, and a program that writes more than its colours would write for pixels that are hidden.
//! * **A pipeline that no list has** is made as soon as the engine creates it ([`super::met`]), with the form that fades if it may, one after the other on a
//!   thread's time that nobody else needs ([`maker`]). Not by AMD's compiler, which the game does not outlive if it crashes too often.
//!
//! Nothing is ever left out here, and no dispatch goes another way: what has no relative waits as before.
use std::sync::mpsc::channel;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use super::ahead;
use super::desc::Pipeline;
use super::pipelines::Made;

/// So many turns of the pipelines ([`super::pipelines::Pipelines::turn`], a second each) without a stand-in, and the next one is another case.
pub(super) const APART: u32 = 2;
/// How long the next pipeline that no list has waits for the one before.
const PATIENCE: Duration = Duration::from_secs(60);

pub(super) fn on() -> bool {
    #[cfg(test)]
    if tests::ON.get() {
        return true;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_RENDER_RELATIVES");
        if on {
            tracing::info!("PC renderer: a draw takes the other form of its pipeline while its own is not there (XIAOHU_NATIVE_PC_RENDER_RELATIVES=1)");
        }
        on
    })
}

/// What the other form of a pipeline makes of a draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StandsIn {
    /// What should fade is there whole.
    Whole,
    /// The same picture.
    Alike,
}

/// Whether the other form may draw in the place of one that is not there, and what comes of it. `quad`: the one that is not there is that which leaves pixels out.
pub(super) fn of(p: &Pipeline, quad: bool) -> Option<StandsIn> {
    let g = p.graphics.as_ref()?;
    // (The form that leaves pixels out has the samples of all of them, the usual one those the engine says.)
    if g.samples.Count > 1 || g.sample_mask & 1 == 0 {
        return None;
    }
    if quad { ahead::is_world_colour(p).then_some(StandsIn::Whole) } else { (p.pixel.is_none() || ahead::is_world_colour(p)).then_some(StandsIn::Alike) }
}

/// The forms of a pipeline that somebody may draw with soon.
fn forms(p: &Pipeline) -> impl Iterator<Item = bool> {
    std::iter::once(false).chain(ahead::fades(p).then_some(true))
}

/// Has pipelines made by `prepare`, which only asks for one, on a thread of its own that waits for each before it asks for the next: so they keep no more than one
/// of the threads that make things ahead from what is on disk and wanted sooner. What this gives only leaves a pipeline there.
pub(super) fn maker(prepare: impl Fn(&Pipeline, bool) -> Arc<Made> + Send + 'static) -> std::io::Result<impl Fn(&Pipeline)> {
    let (to_make, waiting) = channel::<Pipeline>();
    let work = move || {
        for p in waiting {
            for quad in forms(&p) {
                let _ = prepare(&p, quad).wait(PATIENCE);
            }
        }
    };
    std::thread::Builder::new().name("pc-unlisted".into()).spawn(work)?;
    // (An error: the thread is gone, and a draw has it made as before.)
    Ok(move |p: &Pipeline| drop(to_make.send(p.clone())))
}

#[cfg(test)]
pub(super) mod tests {
    use windows::Win32::Graphics::Dxgi::Common::*;

    use super::super::created::plain;
    use super::super::desc::Graphics;
    use super::*;

    thread_local! {
        /// This thread draws as with the switch.
        pub(in crate::render) static ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn drawing(pixel: Option<u64>, targets: &[i32], depth: i32) -> Pipeline {
        let mut g = Graphics { depth_format: DXGI_FORMAT(depth), sample_mask: u32::MAX, ..plain() };
        g.targets.NumRenderTargets = targets.len() as u32;
        g.targets.RTFormats[..targets.len()].copy_from_slice(&targets.iter().map(|&f| DXGI_FORMAT(f)).collect::<Vec<_>>());
        Pipeline { compute: None, mesh: Some(1), vertex: None, pixel, graphics: Some(g) }
    }

    #[test]
    fn only_the_worlds_colours_are_drawn_whole_for_what_fades() {
        const WORLD: [i32; 6] = [29, 28, 28, 28, 34, 28];
        let world = drawing(Some(2), &WORLD, 20);
        assert_eq!([true, false].map(|quad| of(&world, quad)), [Some(StandsIn::Whole), Some(StandsIn::Alike)]);
        assert_eq!(of(&drawing(Some(2), &[29, 28, 34], 20), true), Some(StandsIn::Whole));
        // The world's depth alone, a shadow, a picture without depth, the world's formats over another depth, light on what is seen through.
        let others = [drawing(None, &[], 20), drawing(Some(2), &[], 55), drawing(Some(2), &[28], 0), drawing(Some(2), &WORLD, 40), drawing(Some(2), &[10], 20)];
        assert!(others.iter().all(|p| of(p, true).is_none() && of(p, false) == p.pixel.is_none().then_some(StandsIn::Alike)));
        // No dispatch, and nothing that is drawn with some of its samples.
        let dispatch = Pipeline { compute: Some(3), mesh: None, vertex: None, pixel: None, graphics: None };
        assert!([true, false].iter().all(|&quad| of(&dispatch, quad).is_none()));
        let (mut none, mut four) = (world.clone(), world);
        none.graphics.as_mut().unwrap().sample_mask = 0xfffe;
        four.graphics.as_mut().unwrap().samples.Count = 4;
        assert!([none, four].iter().all(|p| of(p, true).is_none() && of(p, false).is_none()));
    }

    #[test]
    fn what_may_fade_is_made_in_both_forms() {
        let of = |p: &Pipeline| forms(p).collect::<Vec<_>>();
        // (The world's depth alone fades too: that form is made, though the usual one never stands in for it.)
        assert_eq!([drawing(Some(2), &[29, 28, 34], 20), drawing(None, &[], 20)].map(|p| of(&p)), [[false, true]; 2]);
        assert_eq!([drawing(None, &[], 55), drawing(Some(2), &[28], 0)].map(|p| of(&p)), [[false]; 2]);
    }
}
