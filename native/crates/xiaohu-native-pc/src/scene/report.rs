//! What a benchmark scene (`benchmark NAME`) came to: `summary.json` in the shots folder, written anew at every stop, so
//! a run that dies or stalls leaves `"outcome": "incomplete"` and never looks like one that went well. A stop is a
//! `go` and the steps up to the next; a failed one is recorded and the scene goes on with the next.

use std::fmt::Write as _;
use std::path::PathBuf;

/// The frames of one `measure`.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Measured {
    pub(super) name: String,
    /// How long each took, in milliseconds. Never empty.
    pub(super) times: Vec<f32>,
    /// Another program's window was in front at some time of it.
    pub(super) unfocused: bool,
}

impl Measured {
    fn stats(&self) -> (usize, f32, f32, f32, f32) {
        let mut sorted = self.times.clone();
        sorted.sort_unstable_by(f32::total_cmp);
        let n = sorted.len();
        let long: f32 = sorted.iter().sum();
        let fps = 1000.0 * n as f32 / long.max(1.0);
        let p99 = sorted[(n * 99).div_ceil(100).saturating_sub(1)];
        let worst = sorted[n - 1];
        (n, long, fps, p99, worst)
    }

    fn write_json(&self, out: &mut String, indent: &str) {
        let (frames, duration_ms, fps, p99_ms, worst_ms) = self.stats();
        let _ = writeln!(out, "{indent}{{");
        let _ = writeln!(out, "{indent}  \"name\": {},", json_str(&self.name));
        let _ = writeln!(out, "{indent}  \"frames\": {frames},");
        let _ = writeln!(out, "{indent}  \"duration_ms\": {},", json_f32(duration_ms));
        let _ = writeln!(out, "{indent}  \"fps\": {},", json_f32(fps));
        let _ = writeln!(out, "{indent}  \"p99_ms\": {},", json_f32(p99_ms));
        let _ = writeln!(out, "{indent}  \"worst_ms\": {},", json_f32(worst_ms));
        let _ = writeln!(out, "{indent}  \"unfocused\": {}", self.unfocused);
        let _ = write!(out, "{indent}}}");
    }
}

#[derive(Debug, Clone, Default)]
struct Stop {
    name: String,
    /// `not_run`, `running`, `passed`, `failed` or `cancelled`.
    status: &'static str,
    error: Option<String>,
    conditions: Conditions,
    shots: Vec<String>,
    measures: Vec<Measured>,
    /// The player had the controls: its pictures may show their view.
    player_took_over: bool,
}

/// What the scene last asked of the world.
#[derive(Debug, Clone, Default)]
pub(super) struct Conditions {
    pub(super) clock: Option<(u32, u32)>,
    pub(super) weather: Option<String>,
    pub(super) wanted: u32,
    pub(super) invincible: bool,
}

#[derive(Debug)]
pub(super) struct Report {
    name: String,
    file: PathBuf,
    /// The scene's own text and the lines of `settings.ini`, for running it the same way again.
    pub(super) scene: String,
    pub(super) settings: Vec<String>,
    stops: Vec<Stop>,
    /// The stop under way.
    current: Option<usize>,
    /// How many `go`s have begun.
    begun: usize,
    pub(super) conditions: Conditions,
    /// `completed`, `failed`, `cancelled`, or while it runs `incomplete`.
    outcome: &'static str,
    error: Option<String>,
}

impl Report {
    pub(super) fn new(name: String, stops: impl Iterator<Item = String>, file: PathBuf) -> Report {
        let stops = stops.map(|name| Stop { name, status: "not_run", ..Stop::default() }).collect();
        Report {
            name,
            file,
            scene: String::new(),
            settings: Vec::new(),
            stops,
            current: None,
            begun: 0,
            conditions: Conditions::default(),
            outcome: "incomplete",
            error: None,
        }
    }

    fn stop(&mut self) -> Option<&mut Stop> {
        self.stops.get_mut(self.current?)
    }

    /// The stop under way is over, and went well unless it has failed.
    fn close(&mut self) {
        let conditions = self.conditions.clone();
        if let Some(stop) = self.stop().filter(|stop| stop.status == "running") {
            stop.status = "passed";
            stop.conditions = conditions;
        }
        self.current = None;
    }

    /// The next `go` begins.
    pub(super) fn begins(&mut self) {
        self.close();
        self.current = Some(self.begun);
        self.begun += 1;
        if let Some(stop) = self.stop() {
            stop.status = "running";
        }
        self.write();
    }

    /// The stop under way has failed; false: there is none, so it is the whole run that has.
    pub(super) fn fails(&mut self, why: &str) -> bool {
        let conditions = self.conditions.clone();
        let Some(stop) = self.stop() else { return false };
        stop.status = "failed";
        stop.error = Some(why.to_owned());
        stop.conditions = conditions;
        self.current = None;
        self.write();
        true
    }

    pub(super) fn shot(&mut self, file: String) {
        if let Some(stop) = self.stop() {
            stop.shots.push(file);
        }
    }

    pub(super) fn measured(&mut self, measured: Measured) {
        if let Some(stop) = self.stop() {
            stop.measures.push(measured);
        }
    }

    pub(super) fn taken_over(&mut self) {
        if let Some(stop) = self.stop() {
            stop.player_took_over = true;
        }
    }

    /// The scene has ended, `lost` if it could not go on.
    pub(super) fn ends(&mut self, lost: Option<&str>) {
        match lost {
            Some(why) => {
                self.fails(why);
                self.error = Some(why.to_owned());
            }
            None => self.close(),
        }
        let passed = self.stops.iter().all(|stop| stop.status == "passed");
        self.outcome = if lost.is_none() && passed { "completed" } else { "failed" };
        self.write();
    }

    /// The player ended the run: the stop under way is cancelled with it.
    pub(super) fn cancels(&mut self) {
        let conditions = self.conditions.clone();
        if let Some(stop) = self.stop() {
            stop.status = "cancelled";
            stop.conditions = conditions;
        }
        self.current = None;
        self.outcome = "cancelled";
        self.write();
    }

    #[cfg(test)]
    pub(super) fn outcome(&self) -> &'static str {
        self.outcome
    }

    #[cfg(test)]
    pub(super) fn stop_statuses(&self) -> Vec<&'static str> {
        self.stops.iter().map(|s| s.status).collect()
    }

    /// Serializes the summary as pretty-printed JSON.
    pub(super) fn json_string(&self) -> String {
        let mut out = String::from("{\n");
        let _ = writeln!(out, "  \"schema_version\": 1,");
        let _ = writeln!(out, "  \"benchmark\": {},", json_str(&self.name));
        let _ = writeln!(out, "  \"xiaohu_native_version\": {},", json_str(env!("CARGO_PKG_VERSION")));
        let _ = writeln!(out, "  \"outcome\": {},", json_str(self.outcome));
        let _ = writeln!(out, "  \"error\": {},", json_opt_str(self.error.as_deref()));
        out.push_str("  \"stops\": [");
        if !self.stops.is_empty() {
            out.push('\n');
            for (i, stop) in self.stops.iter().enumerate() {
                let c = &stop.conditions;
                let clock = c.clock.map(|(h, m)| format!("{h:02}:{m:02}"));
                out.push_str("    {\n");
                let _ = writeln!(out, "      \"name\": {},", json_str(&stop.name));
                let _ = writeln!(out, "      \"status\": {},", json_str(stop.status));
                let _ = writeln!(out, "      \"error\": {},", json_opt_str(stop.error.as_deref()));
                let _ = writeln!(out, "      \"clock\": {},", json_opt_str(clock.as_deref()));
                let _ = writeln!(out, "      \"weather\": {},", json_opt_str(c.weather.as_deref()));
                let _ = writeln!(out, "      \"wanted\": {},", c.wanted);
                let _ = writeln!(out, "      \"invincible\": {},", c.invincible);
                out.push_str("      \"shots\": [");
                for (j, shot) in stop.shots.iter().enumerate() {
                    if j > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&json_str(shot));
                }
                out.push_str("],\n");
                out.push_str("      \"measures\": [");
                if !stop.measures.is_empty() {
                    out.push('\n');
                    for (j, m) in stop.measures.iter().enumerate() {
                        m.write_json(&mut out, "        ");
                        if j + 1 < stop.measures.len() {
                            out.push(',');
                        }
                        out.push('\n');
                    }
                    out.push_str("      ");
                }
                out.push_str("],\n");
                let _ = writeln!(out, "      \"player_took_over\": {}", stop.player_took_over);
                out.push_str("    }");
                if i + 1 < self.stops.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str("  ");
        }
        out.push_str("],\n");
        out.push_str("  \"settings_ini\": [");
        if !self.settings.is_empty() {
            out.push('\n');
            for (i, line) in self.settings.iter().enumerate() {
                let _ = write!(out, "    {}", json_str(line));
                if i + 1 < self.settings.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str("  ");
        }
        out.push_str("],\n");
        let _ = writeln!(out, "  \"scene\": {}", json_str(&self.scene));
        out.push_str("}\n");
        out
    }

    /// The whole file at once: a half-written one is never read.
    pub(super) fn write(&self) {
        let part = self.file.with_extension("json.part");
        let written = std::fs::write(&part, self.json_string().as_bytes()).and_then(|()| std::fs::rename(&part, &self.file));
        if let Err(why) = written {
            tracing::warn!("scene: {}: {why}", self.file.display());
        }
    }
}

fn json_f32(v: f32) -> String {
    if v.is_finite() { format!("{v}") } else { "null".to_owned() }
}

fn json_opt_str(v: Option<&str>) -> String {
    match v {
        Some(s) => json_str(s),
        None => "null".to_owned(),
    }
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_formats_valid_json_and_tracks_outcomes() {
        let mut r = Report::new("demo".into(), ["a".into(), "b".into()].into_iter(), PathBuf::from("unused/summary.json"));
        assert_eq!(r.outcome(), "incomplete");
        assert_eq!(r.stop_statuses(), ["not_run", "not_run"]);
        r.conditions.clock = Some((12, 0));
        r.conditions.weather = Some("am_sunny".into());
        r.conditions.wanted = 0;
        r.conditions.invincible = true;
        r.begins();
        assert_eq!(r.stop_statuses(), ["running", "not_run"]);
        r.shot("a-1.png".into());
        r.measured(Measured { name: "pan".into(), times: vec![10.0; 20], unfocused: false });
        r.begins();
        r.fails("no present progress");
        r.ends(None);
        assert_eq!(r.outcome(), "failed");
        assert_eq!(r.stop_statuses(), ["passed", "failed"]);
        let text = r.json_string();
        assert!(text.contains("\"benchmark\": \"demo\""));
        assert!(text.contains("\"xiaohu_native_version\":"));
        assert!(text.contains("\"outcome\": \"failed\""));
        assert!(text.contains("\"shots\": [\"a-1.png\"]"));
        assert!(text.contains("\"fps\": 100"));
        assert!(text.contains("\"p99_ms\": 10"));
    }
}
