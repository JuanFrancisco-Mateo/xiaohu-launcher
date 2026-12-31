//! How far the setup is, in lines the launcher reads: `step <n> <of> <label> <done> <total>`, `steps done`, `failed: <why>`.
//!
//! The long work is done in processes of their own, which print such lines about themselves alone; [`Course`] makes one count of them.
use std::io::{BufRead, BufReader};
use std::process::{Command, ExitStatus, Stdio};

use anyhow::{Context, Result};

const STEP: &str = "step ";
pub(crate) const DONE: &str = "steps done";
pub(crate) const FAILED: &str = "failed: ";

/// One line; `pipelines`: so many made of so many missing, where that is known.
pub(crate) fn line(step: usize, steps: usize, label: &str, (done, total): (u64, u64), pipelines: Option<(u64, u64)>) -> String {
    let counted = pipelines.map_or(String::new(), |(made, of)| format!(" {made} {of}"));
    format!("{STEP}{step} {steps} {label} {done} {total}{counted}")
}

/// How far such a line says its step is, of a hundred.
pub(crate) fn percent(line: &str) -> Option<u64> {
    let mut numbers = line.strip_prefix(STEP)?.split(' ').skip(3).map_while(|word| word.parse::<u64>().ok());
    let (done, total) = (numbers.next()?, numbers.next()?);
    (total > 0).then(|| (done.saturating_mul(100) / total).min(100))
}

/// The whole setup: so many processes with steps, and the one that runs now.
pub(crate) struct Course {
    pub(crate) now: usize,
    pub(crate) of: usize,
}

/// What a line of such a process is for us.
#[derive(Debug, PartialEq)]
enum Said {
    Print(String),
    Nothing,
    Failed(String),
}

impl Course {
    fn says(&self, line: &str) -> Said {
        let line = line.trim_end();
        if line == DONE {
            // (Only this process alone is done.)
            return Said::Nothing;
        }
        if let Some(why) = line.strip_prefix(FAILED) {
            return Said::Failed(why.to_owned());
        }
        // (Most have one step. One that comes to a second counts on from ours.)
        let own = |rest: &str| {
            let first = rest.split(' ').next()?.parse::<usize>().unwrap_or(1);
            Some((self.now + first.saturating_sub(1), rest.splitn(3, ' ').nth(2)?.to_owned()))
        };
        match line.strip_prefix(STEP).and_then(own) {
            Some((now, rest)) => Said::Print(format!("{STEP}{now} {} {rest}", self.of.max(now))),
            None => Said::Print(line.to_owned()),
        }
    }

    /// Runs it to its end and passes on what it says. How it ended, and why it says it failed.
    pub(crate) fn through(&self, command: &mut Command) -> Result<(ExitStatus, Option<String>)> {
        self.heard(command, &mut |_| {})
    }

    /// The same; `hears` is told each line that is passed on.
    pub(crate) fn heard(&self, command: &mut Command, hears: &mut dyn FnMut(&str)) -> Result<(ExitStatus, Option<String>)> {
        let mut other = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().context("starting a process of the setup")?;
        let mut failed = None;
        for line in BufReader::new(other.stdout.take().context("what it says")?).split(b'\n') {
            match self.says(&String::from_utf8_lossy(&line?)) {
                Said::Print(line) => {
                    hears(&line);
                    println!("{line}");
                }
                Said::Failed(why) => failed = Some(why),
                Said::Nothing => {}
            }
        }
        Ok((other.wait()?, failed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_processes_make_one_count() {
        let second = Course { now: 2, of: 2 };
        assert_eq!(second.says(&line(1, 1, "preload.step.build", (3, 9), Some((1, 4)))), Said::Print("step 2 2 preload.step.build 3 9 1 4".into()));
        assert_eq!(second.says(&line(2, 2, "preload.step.build", (0, 5), None)), Said::Print("step 3 3 preload.step.build 0 5".into()));
        assert_eq!(second.says("steps done\r"), Said::Nothing);
        assert_eq!(second.says("failed: the disk is full\r"), Said::Failed("the disk is full".into()));
        assert_eq!(second.says("native         made 9 programs"), Said::Print("native         made 9 programs".into()));
        assert_eq!(second.says("step by step"), Said::Print("step by step".into()));
    }

    #[test]
    fn a_line_says_how_far_it_is() {
        let lines = [line(1, 2, "native.step.programs", (43, 100), None), line(1, 1, "a", (9, 9), Some((1, 4))), line(1, 1, "a", (0, 0), None)];
        assert_eq!(lines.map(|line| percent(&line)), [Some(43), Some(100), None]);
        assert_eq!(["steps done", "step by step", "native         made 9 programs"].map(percent), [None; 3]);
    }
}
