//! How the panels look, as the player wants it: the options of Xiaohu Native's menu (`panel_*`, `stats_*`), each with the environment variable that says it
//! at the start.
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The parts of the whole panel that can be left out, by their variables and the menu's names; whether they are there if nothing is said (what
/// Classic's panel has is).
const PARTS: [(&str, &str, bool); 10] = [
    ("XIAOHU_NATIVE_PANEL_FPS", "stats_fps", true),
    ("XIAOHU_NATIVE_PANEL_GAME", "stats_game", false),
    ("XIAOHU_NATIVE_PANEL_PICTURE", "stats_picture", false),
    ("XIAOHU_NATIVE_PANEL_GPU", "stats_gpu", true),
    ("XIAOHU_NATIVE_PANEL_MEMORY", "stats_memory", true),
    ("XIAOHU_NATIVE_PANEL_CPU", "stats_cpu", true),
    ("XIAOHU_NATIVE_PANEL_SPECS", "stats_specs", false),
    ("XIAOHU_NATIVE_PANEL_GRAPHS", "stats_graphs", true),
    ("XIAOHU_NATIVE_PANEL_COST", "stats_cost", false),
    ("XIAOHU_NATIVE_PANEL_GPU_TEMP", "stats_gpu_temp", false),
];

/// One of them, by its place in [`PARTS`].
#[derive(Clone, Copy, Debug)]
pub(super) enum Part {
    Fps,
    Game,
    Picture,
    Gpu,
    Memory,
    Cpu,
    Specs,
    Graphs,
    Cost,
    Warm,
}

/// The rest: variables and names.
const OTHERS: [(&str, &str); 5] = [
    ("XIAOHU_NATIVE_PANEL_CORNER", "panel_corner"),
    ("XIAOHU_NATIVE_PANEL_OPACITY", "panel_opacity"),
    ("XIAOHU_NATIVE_PANEL_SMALL_DETAIL", "panel_small_detail"),
    ("XIAOHU_NATIVE_PANEL_SEE", "stats_see"),
    ("XIAOHU_NATIVE_UI_PCT", "ui_pct"),
];

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Look {
    /// Whether they are on the right side, and at the bottom; none: `panel_side` of the settings says the side.
    pub(super) corner: Option<[bool; 2]>,
    /// How much the ground of the fps line covers, and how much one sees through that of the whole panel (0 to 1).
    pub(super) opacity: f32,
    pub(super) see: f32,
    /// The small one says more than how fast it is.
    pub(super) detail: bool,
    /// The scale of the text in percent, in the place of the one for the picture's height.
    pub(super) percent: Option<u32>,
    pub(super) parts: [bool; PARTS.len()],
}

impl Default for Look {
    fn default() -> Look {
        Look { corner: None, opacity: 1.0, see: 0.0, detail: false, percent: None, parts: PARTS.map(|p| p.2) }
    }
}

impl Look {
    fn of(says: impl Fn(&str) -> Option<String>) -> Look {
        let mut look = Look::default();
        let names = OTHERS.into_iter().chain(PARTS.map(|(variable, key, _)| (variable, key)));
        for (variable, key) in names {
            if let Some(value) = says(variable).filter(|v| !v.trim().is_empty()) {
                look.set(key, &value);
            }
        }
        look
    }

    /// An option by the menu's name for it; what is no value of it is its usual one. `false`: it is none of these.
    pub(super) fn set(&mut self, key: &str, value: &str) -> bool {
        let (value, usual) = (value.trim(), Look::default());
        let part = || value.trim_end_matches('%').parse::<f32>().ok().map(|n| n.clamp(0.0, 100.0) / 100.0);
        let off = matches!(value, "0" | "off" | "false" | "hidden");
        match key {
            "panel_corner" => {
                self.corner = match value {
                    "top-left" | "left" => Some([false, false]),
                    "top-right" | "right" => Some([true, false]),
                    "bottom-left" => Some([false, true]),
                    "bottom-right" => Some([true, true]),
                    _ => None,
                }
            }
            "panel_opacity" => self.opacity = part().unwrap_or(usual.opacity),
            "panel_small_detail" => self.detail = !off && !value.is_empty(),
            "stats_see" => self.see = part().unwrap_or(usual.see),
            "ui_pct" => self.percent = value.parse().ok().filter(|&n| n >= 50).map(|n: u32| n.min(400)),
            _ => match PARTS.iter().position(|p| p.1 == key) {
                Some(i) => self.parts[i] = if value.is_empty() { PARTS[i].2 } else { !off },
                None => return false,
            },
        }
        true
    }

    pub(super) fn has(&self, part: Part) -> bool {
        self.parts[part as usize]
    }
}

static LOOK: Mutex<Option<Look>> = Mutex::new(None);

fn held() -> MutexGuard<'static, Option<Look>> {
    LOOK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn from_start() -> Look {
    Look::of(|name| std::env::var(name).ok())
}

pub(super) fn now() -> Look {
    held().get_or_insert_with(from_start).clone()
}

/// The menu changes one of the options, by Xiaohu Native's name for it (`panel_corner`, `panel_opacity`, `panel_small_detail`, `stats_*`): the
/// panel follows with its next figures. `false`: it is none of these.
#[allow(dead_code, reason = "for Xiaohu Native's menu, which has these options")]
pub(crate) fn set(key: &str, value: &str) -> bool {
    held().get_or_insert_with(from_start).set(key, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_come_from_the_start_and_from_the_menu() {
        assert_eq!(Look::of(|_| None), Look::default());
        let says = [("XIAOHU_NATIVE_PANEL_CORNER", "bottom-right"), ("XIAOHU_NATIVE_PANEL_OPACITY", "75"), ("XIAOHU_NATIVE_PANEL_GRAPHS", "0"), ("XIAOHU_NATIVE_PANEL_COST", "1"), ("XIAOHU_NATIVE_UI_PCT", "20")];
        let mut look = Look::of(|name| says.iter().find(|s| s.0 == name).map(|s| s.1.to_owned()));
        assert_eq!((look.corner, look.opacity, look.percent), (Some([true, true]), 0.75, None));
        assert!(!look.has(Part::Graphs) && look.has(Part::Cost) && look.has(Part::Fps));
        assert!(look.set("stats_see", "25%") && look.set("stats_graphs", "1") && look.set("panel_opacity", "much"));
        assert_eq!((look.see, look.has(Part::Graphs), look.opacity, look.detail), (0.25, true, 1.0, false));
        assert!(!look.set("vignette", "off"));
        // Each part is where its name says.
        assert_eq!([Part::Fps, Part::Specs, Part::Cost].map(|p| PARTS[p as usize].1), ["stats_fps", "stats_specs", "stats_cost"]);
    }
}
