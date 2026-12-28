//! Test-only automatic upscaler render-scale cycling (`XIAOHU_TEST_UPSCALE_CYCLE`,
//! alias `VICTORY_TEST_UPSCALE_CYCLE`, default OFF).
//!
//! When unset, nothing is registered and no per-present work runs.
//! When set to `<seconds>` or `<seconds>:<scale1>,<scale2>,...`, waits until the
//! world enters (`>= 500` draws in a frame), waits 20 s, then cycles the upscaler
//! render scale every `<seconds>` through the exact same `When::Reset` / `ours`
//! path used by the F10 menu's `upscaler_mode` setting.

use std::ffi::OsStr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use xiaohu_game::settings::{SETTINGS, Target};

/// Default cycle sequence: balanced -> quality -> performance -> balanced ->
/// ultra quality -> balanced, repeating.
const DEFAULT_SCALES: &[f64] = &[0.58, 0.667, 0.5, 0.58, 0.77, 0.58];

/// Draw count threshold matching `capture.rs::frame_drew` and `replay/capture.rs`
/// for "the world is in".
const WORLD_DRAW_THRESHOLD: u64 = 500;

/// Delay after world entry before the first scale switch.
const START_DELAY: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq)]
struct Config {
    interval: Duration,
    scales: Vec<f64>,
}

#[derive(Debug, Default)]
struct CycleState {
    last_draws: u64,
    world_started_at: Option<Instant>,
    next_switch_at: Option<Instant>,
    index: usize,
    switches: u64,
    warned_not_live: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Idle,
    WorldEntered { frame_draws: u64 },
    Switch { number: u64, scale: f64 },
}

static CONFIG: OnceLock<Config> = OnceLock::new();
static CYCLE_STATE: Mutex<CycleState> = Mutex::new(CycleState {
    last_draws: 0,
    world_started_at: None,
    next_switch_at: None,
    index: 0,
    switches: 0,
    warned_not_live: false,
});

fn non_empty<'a>(value: Option<&'a OsStr>) -> Option<&'a OsStr> {
    value.filter(|raw| raw.to_str().is_none_or(|s| !s.trim().is_empty()))
}

fn strip_quotes(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .map(str::trim)
        .unwrap_or(s)
}

fn parse_scale_token(token: &str) -> Result<f64, String> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err("empty scale entry".to_owned());
    }
    let lookup = super::upscaler_scale_alias(trimmed);
    if let Some(def) = SETTINGS.iter().find(|s| s.target == Target::UpscalerScale)
        && let Some(choice) = def
            .choices
            .iter()
            .find(|c| c.text.eq_ignore_ascii_case(lookup))
    {
        return Ok(choice.value);
    }
    match trimmed.parse::<f64>() {
        Ok(v) if v.is_finite() && (0.33..=1.0).contains(&v) => Ok(v),
        _ => Err(format!(
            "invalid scale {trimmed:?} (expected 0.33..=1.0 or an upscaler_mode choice)"
        )),
    }
}

fn parse_env(
    primary: Option<&OsStr>,
    alias: Option<&OsStr>,
) -> Result<Option<Config>, String> {
    let Some(raw) = non_empty(primary).or_else(|| non_empty(alias)) else {
        return Ok(None);
    };
    let Some(text) = raw.to_str() else {
        return Err(format!("{raw:?} is not Unicode text"));
    };
    let word = strip_quotes(text.trim());
    if word.is_empty()
        || word == "0"
        || word.eq_ignore_ascii_case("off")
        || word.eq_ignore_ascii_case("false")
        || word.eq_ignore_ascii_case("no")
    {
        return Ok(None);
    }

    let (secs_part, list_part) = match word.split_once(':') {
        Some((s, l)) => (s.trim(), Some(l.trim())),
        None => (word, None),
    };

    let secs = secs_part
        .parse::<f64>()
        .map_err(|_| format!("invalid interval seconds {secs_part:?}"))?;
    if !secs.is_finite() || secs <= 0.0 {
        return Err(format!("interval seconds must be finite and > 0, got {secs_part:?}"));
    }

    let scales = match list_part {
        None => DEFAULT_SCALES.to_vec(),
        Some(list) => {
            if list.is_empty() {
                return Err("empty scale list after ':'".to_owned());
            }
            let mut parsed = Vec::new();
            for item in list.split(',') {
                parsed.push(parse_scale_token(item)?);
            }
            parsed
        }
    };

    Ok(Some(Config {
        interval: Duration::from_secs_f64(secs),
        scales,
    }))
}

fn pick_next_scale(scales: &[f64], index: &mut usize, current_scale: f64) -> f64 {
    let current_bits = (current_scale as f32).to_bits();
    let len = scales.len();
    for offset in 0..len {
        let i = (*index + offset) % len;
        let candidate = scales[i];
        if (candidate as f32).to_bits() != current_bits {
            *index = (i + 1) % len;
            return candidate;
        }
    }
    let i = *index % len;
    let candidate = scales[i];
    *index = (i + 1) % len;
    candidate
}

impl CycleState {
    fn step(
        &mut self,
        cfg: &Config,
        total_draws: u64,
        now: Instant,
        current_scale: f64,
    ) -> Step {
        let frame_draws = total_draws.saturating_sub(self.last_draws);
        self.last_draws = total_draws;

        if self.world_started_at.is_none() {
            if frame_draws >= WORLD_DRAW_THRESHOLD {
                self.world_started_at = Some(now);
                self.next_switch_at = Some(now + START_DELAY);
                return Step::WorldEntered { frame_draws };
            }
            return Step::Idle;
        }

        if self.next_switch_at.is_some_and(|due| now >= due) {
            self.next_switch_at = Some(now + cfg.interval);
            let scale = pick_next_scale(&cfg.scales, &mut self.index, current_scale);
            self.switches += 1;
            return Step::Switch {
                number: self.switches,
                scale,
            };
        }

        Step::Idle
    }
}

/// Reads `XIAOHU_TEST_UPSCALE_CYCLE` (alias `VICTORY_TEST_UPSCALE_CYCLE`) once
/// during `settings::load` and registers the per-present hook only when enabled.
pub(super) fn init() {
    let primary = std::env::var_os("XIAOHU_TEST_UPSCALE_CYCLE");
    let alias = std::env::var_os("VICTORY_TEST_UPSCALE_CYCLE");
    let cfg = match parse_env(primary.as_deref(), alias.as_deref()) {
        Ok(Some(cfg)) => cfg,
        Ok(None) => return,
        Err(why) => {
            tracing::warn!(
                "test upscale cycle: invalid XIAOHU_TEST_UPSCALE_CYCLE ({why}); hook stays off"
            );
            return;
        }
    };

    tracing::info!(
        interval_secs = cfg.interval.as_secs_f64(),
        start_delay_secs = START_DELAY.as_secs(),
        scales = ?cfg.scales,
        "test upscale cycle: enabled (every {} s starting {} s after world entry, scales {:?})",
        cfg.interval.as_secs_f64(),
        START_DELAY.as_secs(),
        cfg.scales
    );

    if CONFIG.set(cfg).is_ok() {
        let _ = xiaohu_gpu::queue::TEST_UPSCALE_CYCLE_PRESENT.set(on_present);
    }
}

fn on_present(frame: u64, total_draws: u64) {
    let Some(cfg) = CONFIG.get() else {
        return;
    };
    let current_scale = xiaohu_gpu::dlss::current_scale();
    let step = {
        let mut st = CYCLE_STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.step(cfg, total_draws, Instant::now(), current_scale)
    };

    match step {
        Step::Idle => {}
        Step::WorldEntered { frame_draws } => {
            tracing::info!(
                frame,
                frame_draws,
                start_delay_secs = START_DELAY.as_secs(),
                "test upscale cycle: world entered; first switch in {} s",
                START_DELAY.as_secs()
            );
        }
        Step::Switch { number, scale } => match super::apply_live_upscaler_scale(scale) {
            Some(applied) => {
                tracing::info!(
                    switch = number,
                    scale = applied,
                    frame,
                    "test upscale cycle: switch {number} to scale {applied}"
                );
            }
            None => {
                let mut st = CYCLE_STATE.lock().unwrap_or_else(|e| e.into_inner());
                if !st.warned_not_live {
                    st.warned_not_live = true;
                    tracing::warn!(
                        frame,
                        "test upscale cycle: live upscaler frame-reset path is unavailable; skipping switches"
                    );
                }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_env_defaults_off_and_supports_alias_and_custom_lists() {
        assert_eq!(parse_env(None, None), Ok(None));
        assert_eq!(parse_env(Some(OsStr::new("")), None), Ok(None));
        assert_eq!(parse_env(Some(OsStr::new("0")), None), Ok(None));
        assert_eq!(parse_env(Some(OsStr::new("off")), None), Ok(None));
        assert_eq!(parse_env(Some(OsStr::new("false")), None), Ok(None));
        assert_eq!(parse_env(Some(OsStr::new("no")), None), Ok(None));

        let def = parse_env(Some(OsStr::new("5")), None)
            .expect("valid")
            .expect("enabled");
        assert_eq!(def.interval, Duration::from_secs(5));
        assert_eq!(def.scales, DEFAULT_SCALES);

        let from_alias = parse_env(Some(OsStr::new("  ")), Some(OsStr::new("2.5")))
            .expect("valid alias")
            .expect("enabled");
        assert_eq!(from_alias.interval, Duration::from_millis(2500));
        assert_eq!(from_alias.scales, DEFAULT_SCALES);

        let custom = parse_env(Some(OsStr::new("4:0.58, 0.667, 0.5")), None)
            .expect("valid custom")
            .expect("enabled");
        assert_eq!(custom.interval, Duration::from_secs(4));
        assert_eq!(custom.scales, vec![0.58, 0.667, 0.5]);

        let named = parse_env(
            Some(OsStr::new("3:balanced,quality,performance,ultra quality")),
            None,
        )
        .expect("valid named")
        .expect("enabled");
        assert_eq!(named.interval, Duration::from_secs(3));
        assert_eq!(named.scales, vec![0.58, 2.0 / 3.0, 0.5, 0.77]);

        assert!(parse_env(Some(OsStr::new("-2")), None).is_err());
        assert!(parse_env(Some(OsStr::new("abc")), None).is_err());
        assert!(parse_env(Some(OsStr::new("5:")), None).is_err());
        assert!(parse_env(Some(OsStr::new("5:0.2,0.5")), None).is_err());
        assert!(parse_env(Some(OsStr::new("5:1.5")), None).is_err());
        assert!(parse_env(Some(OsStr::new("5:bogus")), None).is_err());
    }

    #[test]
    fn cycle_waits_for_world_then_20s_then_switches_every_interval_repeating() {
        let cfg = Config {
            interval: Duration::from_secs(5),
            scales: DEFAULT_SCALES.to_vec(),
        };
        let mut st = CycleState::default();
        let t0 = Instant::now();
        let mut current = 0.5;

        // Menu/loading frames (< 500 draws) stay idle.
        assert_eq!(st.step(&cfg, 10, t0, current), Step::Idle);
        assert_eq!(
            st.step(&cfg, 200, t0 + Duration::from_secs(30), current),
            Step::Idle
        );

        // First world frame (>= 500 draws/frame) arms the 20 s start delay.
        let t_world = t0 + Duration::from_secs(35);
        assert_eq!(
            st.step(&cfg, 5_200, t_world, current),
            Step::WorldEntered { frame_draws: 5_000 }
        );

        // Still idle at +19 s.
        assert_eq!(
            st.step(&cfg, 10_200, t_world + Duration::from_secs(19), current),
            Step::Idle
        );

        // Switches at +20 s, +25 s, +30 s, ..., repeating without consecutive duplicates.
        let expected = [0.58, 0.667, 0.5, 0.58, 0.77, 0.58, 0.667, 0.5];
        let mut t = t_world + Duration::from_secs(20);
        let mut draws = 15_200;
        for (i, want) in expected.iter().enumerate() {
            assert_eq!(
                st.step(&cfg, draws, t, current),
                Step::Switch {
                    number: (i + 1) as u64,
                    scale: *want,
                }
            );
            current = *want;
            // Mid-interval frame stays idle.
            draws += 5_000;
            assert_eq!(
                st.step(&cfg, draws, t + Duration::from_secs(2), current),
                Step::Idle
            );
            draws += 5_000;
            t += Duration::from_secs(5);
        }
    }

    #[test]
    fn cycle_skips_initial_matching_scale_and_handles_single_entry() {
        let mut idx = 0;
        // Starting at balanced (0.58) immediately advances to quality (0.667).
        assert_eq!(pick_next_scale(DEFAULT_SCALES, &mut idx, 0.58), 0.667);
        assert_eq!(idx, 2);

        // Single-element list never loops forever when current already matches.
        let mut single_idx = 0;
        assert_eq!(pick_next_scale(&[0.77], &mut single_idx, 0.77), 0.77);
        assert_eq!(single_idx, 0);
    }
}
