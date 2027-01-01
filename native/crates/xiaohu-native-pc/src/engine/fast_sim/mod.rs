//! Experimental scheduling for the retail build. See NOTICE.md for the source.
//!
//! All offsets, function signatures and object layouts below are for this image only.
//! The first thread prepares every change before the engine runs. A mismatch leaves
//! every site alone. Once writes begin, an error must abort startup (start::begin).
//!
//! `XIAOHU_NATIVE_PC_WORLD_JOBS=1` ([`WORLD_JOBS`]) takes [`simulation`] alone: the engine's own jobs in fewer steps, with the same result. Nothing moves less
//! often by it. `XIAOHU_NATIVE_FAST_SIM=1` has [`entity_rates`] with it, which lets people, cars and effects far away or out of sight move less often.
//! `XIAOHU_NATIVE_FAR_RATES=1` ([`Rates::Gentle`], and `2`: [`Rates::World`]) has those rates alone, without the two passes for sound and for what is to be loaded: 77 places of the title's
//! code fewer, and at the 30 frames a second of a full processor these two leave nothing out anyway.
mod entity_rates;
mod simulation;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

pub(super) use entity_rates::close;

use super::parts::{FAR_RATES, WORLD_JOBS};

const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

struct Call {
    name: &'static str,
    at: usize,
    expected: [u8; 5],
    with: usize,
}

struct Entry {
    name: &'static str,
    at: usize,
    expected: &'static [u8],
    with: usize,
}

struct ClockRead {
    at: usize,
    old: [u8; 4],
    new: [u8; 4],
}

#[derive(Default)]
struct Plan {
    calls: Vec<Call>,
    entries: Vec<Entry>,
    detours: Vec<(Entry, &'static AtomicUsize)>,
    reads: Vec<ClockRead>,
}

/// Which rates go in: all of them, those of what is in the world, or of these only what no clock runs slower by and nobody in the world can miss: whoever is out
/// of sight moves five times a second at the least, and of what a parked car does only what comes out the same is left out.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Rates {
    All,
    World,
    Gentle,
}

/// Whether rates of ours stand at the title's one call of `levels` ([`entity_rates`]): set when all of them are in place.
static HAS_THE_CALL: AtomicBool = AtomicBool::new(false);

/// Whether that call is ours. Then [`super::far_beat`] takes no call of its own, and is asked from here in the frames that hold nothing back.
pub(super) fn has_the_call() -> bool {
    HAS_THE_CALL.load(Relaxed)
}

/// Whether the title's code that gives everybody a level is the one known here, in the build known here.
///
/// # Safety
/// The title's program is mapped at `base`.
pub(super) unsafe fn levels_known(base: usize) -> bool {
    // SAFETY: by contract.
    crate::title::BUILD == BUILD && unsafe { entity_rates::levels_known(base) }
}

fn enabled(value: Option<&str>) -> bool {
    value == Some("1")
}

/// `1`, or `2`: as far as it goes, and in missions too (`entity_rates/whole.rs`). That one is for a test: what it wins is the most there is to win.
fn far_rates(value: Option<&str>) -> Option<Rates> {
    match value {
        Some("1") => Some(Rates::Gentle),
        Some("2") => Some(Rates::World),
        _ => None,
    }
}

/// What the switch says goes first. Without a word of it the gentle rates go in where the part is wanted: where it takes turns (`XIAOHU_NATIVE_PC_PARTS`).
fn world_rates(value: Option<&str>, wanted: impl FnOnce() -> bool) -> Option<Rates> {
    match value {
        None => wanted().then_some(Rates::Gentle),
        said => far_rates(said),
    }
}

/// What goes in: nothing, or whether the jobs, and which rates.
fn asked(all: bool, world: Option<Rates>, jobs: bool) -> Option<(bool, Option<Rates>)> {
    let rates = if all { Some(Rates::All) } else { world };
    (jobs || rates.is_some()).then_some((jobs || all, rates))
}

/// All ranges must belong to mapped, readable code. No concurrent patchers.
unsafe fn validate(sites: &mut [(usize, &[u8], &str)]) -> Result<(), String> {
    sites.sort_unstable_by_key(|s| s.0);
    let mut end = 0;
    for &(at, expected, name) in sites.iter() {
        if at < end {
            return Err(format!("overlapping fast simulation hooks at {name}"));
        }
        end = at.checked_add(expected.len()).ok_or("invalid hook range")?;
        // SAFETY: the caller holds the image still until all installations finish.
        if unsafe { std::slice::from_raw_parts(at as *const u8, expected.len()) } != expected {
            return Err(format!("unexpected code at {name}"));
        }
    }
    Ok(())
}

// SAFETY: the range belongs to the mapped build. Native keeps the original scene queue.
unsafe fn same(base: usize, start: usize, end: usize, expected: &str) -> bool {
    let code = unsafe { std::slice::from_raw_parts((base + start) as *const u8, end - start) };
    blake3::hash(code).to_hex().as_str() == expected
}

impl Plan {
    /// `jobs`: the title's own jobs in fewer steps. `rates`: what makes things move less often.
    unsafe fn prepare(base: usize, jobs: bool, rates: Option<Rates>) -> Result<Self, String> {
        let mut plan = Plan::default();
        // SAFETY: install checked the build. Modules only populate the plan and their
        // private state here, and have no callers until all hooks have been placed.
        unsafe {
            if jobs {
                simulation::prepare(base, &mut plan)?;
            }
            if let Some(rates) = rates {
                entity_rates::prepare(base, &mut plan, rates)?;
            }
        }
        let mut sites = Vec::new();
        for call in &plan.calls {
            if call.expected[0] != 0xe8 {
                return Err(format!("invalid call at {}", call.name));
            }
            sites.push((call.at, call.expected.as_slice(), call.name));
        }
        for entry in plan
            .entries
            .iter()
            .chain(plan.detours.iter().map(|(entry, _)| entry))
        {
            if !(5..=19).contains(&entry.expected.len()) {
                return Err(format!("invalid entry at {}", entry.name));
            }
            sites.push((entry.at, entry.expected, entry.name));
        }
        for read in &plan.reads {
            sites.push((read.at, &read.old, "sound clock"));
        }
        unsafe { validate(&mut sites) }?;
        Ok(plan)
    }

    unsafe fn apply(self) -> Result<(), String> {
        let failed = |what: &str, e| format!("fast simulation: {what}: {e}");
        // SAFETY: all sites were checked together, are disjoint, and the loader checks
        // each again. Detours displace whole, position-independent instructions. The
        // clock fields are complete RIP displacements, checked against their targets.
        unsafe {
            for (e, original) in &self.detours {
                xiaohu_native_loader::detour(e.at, e.expected, &[], e.with, original)
                    .map_err(|error| failed(e.name, error))?;
            }
            for e in &self.entries {
                xiaohu_native_loader::replace(e.at, e.expected, e.with)
                    .map_err(|error| failed(e.name, error))?;
            }
            for c in &self.calls {
                xiaohu_native_loader::call_site(c.at, &c.expected, c.with)
                    .map_err(|error| failed(c.name, error))?;
            }
            for r in &self.reads {
                xiaohu_native_loader::patch(r.at, &r.old, &r.new)
                    .map_err(|error| failed("sound clock", error))?;
            }
        }
        tracing::info!(
            calls = self.calls.len(),
            replacements = self.entries.len(),
            detours = self.detours.len(),
            clock_reads = self.reads.len(),
            "fast simulation: installed"
        );
        Ok(())
    }
}

/// # Safety
/// Called once on the first thread with the verified Native image, before the engine runs.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let jobs = WORLD_JOBS.wanted();
    let all = enabled(std::env::var("XIAOHU_NATIVE_FAST_SIM").ok().as_deref());
    let world = world_rates(std::env::var("XIAOHU_NATIVE_FAR_RATES").ok().as_deref(), || FAR_RATES.wanted());
    // (The rates that `XIAOHU_NATIVE_FAST_SIM=1` brings are not the part's: its switch does not take them out, so it does not hold them off either.)
    let by_part = !all && world.is_some();
    let Some((steps, rates)) = asked(all, world, jobs) else {
        return Ok(());
    };
    if crate::title::BUILD != BUILD {
        tracing::warn!("fast simulation: unsupported build, left off");
        return Ok(());
    }
    match unsafe { Plan::prepare(base, steps, rates) } {
        Ok(plan) => {
            unsafe { plan.apply() }?;
            if let Some(rates) = rates {
                HAS_THE_CALL.store(true, Relaxed);
                tracing::info!(?rates, "far things: what is far away or out of sight moves less often; not in missions, in cutscenes, nor right behind a cut");
            }
            if by_part {
                FAR_RATES.is_there("people and cars far away or out of sight move less often than the title would have them");
            }
            if jobs {
                WORLD_JOBS.is_there("the world's own jobs take fewer steps");
            }
            Ok(())
        }
        Err(reason) => {
            tracing::warn!(%reason, "fast simulation: left off");
            if jobs {
                WORLD_JOBS.is_not(&reason);
            }
            if by_part {
                FAR_RATES.is_not(&reason);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_one_enables_both_modules() {
        for value in [
            None,
            Some(""),
            Some("0"),
            Some("true"),
            Some(" 1"),
            Some("1 "),
        ] {
            assert!(!enabled(value));
        }
        assert!(enabled(Some("1")));
    }

    #[test]
    fn the_jobs_alone_never_bring_the_rates_with_them() {
        assert_eq!(asked(false, None, false), None);
        assert_eq!(asked(false, None, true), Some((true, None)));
        assert_eq!([asked(true, None, false), asked(true, Some(Rates::Gentle), true)], [Some((true, Some(Rates::All))); 2]);
    }

    #[test]
    fn the_switch_goes_before_the_turns() {
        let [gentle, world] = [Rates::Gentle, Rates::World].map(Some);
        assert_eq!([None, Some("0"), Some("1"), Some("2")].map(|said| world_rates(said, || true)), [gentle, None, gentle, world]);
        assert_eq!([None, Some("0"), Some("1"), Some("2")].map(|said| world_rates(said, || false)), [None, None, gentle, world]);
        // (Nobody asks whether the part is wanted where the switch has said something: that question reads the switch as on or off, and warns of a 2.)
        assert_eq!(world_rates(Some("2"), || unreachable!()), world);
    }

    #[test]
    fn the_worlds_rates_bring_neither_the_jobs_nor_the_sound() {
        let [gentle, world] = [Rates::Gentle, Rates::World].map(Some);
        assert_eq!([None, Some("0"), Some("1"), Some("2"), Some("3")].map(far_rates), [None, None, gentle, world, None]);
        for rates in [gentle, world] {
            assert_eq!(asked(false, rates, false), Some((false, rates)));
            assert_eq!(asked(false, rates, true), Some((true, rates)));
        }
    }

    #[test]
    fn adjacent_sites_are_valid_but_an_overlap_refuses_the_group() {
        let bytes = [1u8; 10];
        let first = bytes.as_ptr().expose_provenance();
        // SAFETY: all ranges lie in bytes. Validation never writes to the buffer.
        unsafe {
            assert!(
                validate(&mut [(first + 5, &bytes[..5], "b"), (first, &bytes[..5], "a")]).is_ok()
            );
            assert!(
                validate(&mut [(first + 4, &bytes[..5], "b"), (first, &bytes[..5], "a")]).is_err()
            );
        }
    }

    #[test]
    fn a_late_mismatch_rejects_all_sites_before_writing() {
        let bytes = [1u8; 10];
        let first = bytes.as_ptr().expose_provenance();
        // SAFETY: as above.
        let result = unsafe { validate(&mut [(first, &[1; 5], "a"), (first + 5, &[2; 5], "b")]) };
        assert!(result.is_err());
        assert_eq!(bytes, [1; 10]);
    }
}
