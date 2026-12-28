//! The fps line by itself, while no panel says it (F4, the menu's "FPS at the top"), and the box in the other corner (F2).
use std::sync::Arc;

use super::super::Pane;
use super::super::brand::grid::Panel;
use super::super::figures::Figures;
use super::{Laid, look, rows};
use crate::settings;

#[derive(Default)]
pub(in super::super) struct Line(Laid);

impl Line {
    /// The line for a picture of this size. None: there is no frame yet, or no room.
    pub(in super::super) fn pane(&mut self, numbers: &Figures, picture: [u32; 2]) -> Option<Arc<Pane>> {
        numbers.frame?;
        let look = look::now();
        self.0.lay(rows::pill(numbers, false, None, &rows::Short::now()), &look, picture, settings::panel_scale(), !settings::panel_left(), look.opacity)
    }
}

/// What stands on the other side than the figures.
#[derive(Default)]
pub(in super::super) struct Beside(Laid);

impl Beside {
    pub(in super::super) fn pane(&mut self, panel: Panel, picture: [u32; 2]) -> Option<Arc<Pane>> {
        let look = look::now();
        let right = look.corner.map_or(!settings::panel_left(), |[right, _]| right);
        self.0.lay(panel, &look::Look { corner: None, ..look }, picture, settings::panel_scale(), !right, 1.0)
    }
}
