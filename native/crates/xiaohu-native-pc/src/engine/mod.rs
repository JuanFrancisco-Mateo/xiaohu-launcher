//! What is changed in the engine itself, apart from the functions that reached for the console (those are [`crate::render`]'s, [`crate::system`]'s
//! and the sound's): mistakes of its own that a PC brings out, sizes it has for one screen only, and what the player's settings ask of it.
//!
//! All of it is of one build of the game. Every change compares the bytes it replaces first; one that does not fit stops the start, for then the
//! program is not the one these tables are of.
use std::sync::atomic::AtomicUsize;

use xiaohu_native_game::hooks::{Function, Hooks};

mod aim_range;
pub(crate) mod at_speed;
mod bare_vehicle;
mod bedside;
mod blocks;
pub(crate) mod body_detail;
pub mod budget;
pub(crate) mod camera_place;
pub mod car_detail;
pub(crate) mod cascade_rest;
mod console_only;
mod corner_room;
mod coronas_batch;
mod cpu_hotspots;
pub(crate) mod crisp_shadows;
pub mod crowds;
pub mod cutscene_bars;
pub(crate) mod cutscene_question;
mod drawn_steps;
mod early_flush;
pub(crate) mod empty_effects;
mod fast_shared_pages;
mod far_beat;
pub(crate) mod far_detail;
pub mod finer;
pub(crate) mod gather_rest;
mod gradient;
pub mod effects;
pub(crate) mod exit_game;
mod extra_guards;
mod fast_sim;
pub mod first_person;
pub(crate) mod fog_rest;
mod fog_trails;
pub(crate) mod frame_heap;
mod full_pool;
pub(crate) mod gap;
pub(crate) mod hidden_wide;
mod hot_loops;
mod in_place;
mod instance_batch;
mod instance_list;
mod job_wake_graded;
pub(crate) mod jobs;
pub(crate) mod lamp_budget;
pub(crate) mod light_halves;
pub(crate) mod light_parts;
mod light_grids;
mod lists_of_returns;
mod lock_loop;
mod many_doors;
pub mod map_cursor;
mod mends;
pub(crate) mod mirror_rest;
pub(crate) mod model_detail;
mod mpmc_pause;
pub(crate) mod object_room;
mod one_shot;
pub(crate) mod order;
mod own_core;
pub(crate) mod parts;
mod parts_guard;
mod people;
mod photos;
pub(crate) mod probe_rest;
mod queue_turn;
pub mod rain;
mod rain_range;
mod ranges;
pub(crate) mod ray_ahead;
pub(crate) mod ray_gather;
mod ray_scene;
mod record_guard;
mod record_room;
pub(crate) mod recording_blocks;
mod reflection_tiles;
mod requests;
pub mod shapes;
mod save_wait;
mod shadow_sharpness;
mod sharp_shadows;
mod shared_shader;
pub(crate) mod sky_rest;
mod small;
mod sound_effects;
mod stale_job;
mod street_lamps;
mod sun_bias;
pub(crate) mod sun_form;
mod tables;
mod textures;
pub mod threads;
pub(crate) mod threads_async;
pub(crate) mod title_ends;
mod tree_change;
mod tree_keys;
mod tree_quality;
mod vehicle_pools;
mod uploads;
pub mod view_angle;
pub(crate) mod beats;
pub(crate) mod puddle_rest;
mod wait_events;
mod warm_wakes;
mod water_clock;
pub(crate) mod water_rest;
pub(crate) mod wave_rest;
mod weather;
mod weathers;
pub mod wide_interface;
mod wide_spare;
mod world_fade;

pub(crate) use mends::{over_60, scripts_asked};
pub use small::leave_out_levels;
pub(crate) use small::set_auto_coarser;

/// Where the engine has its functions and data.
pub fn places() -> Result<&'static Hooks, String> {
    xiaohu_native_game::hooks::hooks(crate::title::BUILD).ok_or_else(|| "the engine: no table for this build of the game".into())
}

/// What a table must have for this build.
fn known<T>(entry: Option<T>, what: &str) -> Result<T, String> {
    entry.ok_or_else(|| format!("the engine: {what} is not in the table for this build"))
}

/// Puts `ours` before a function of the engine's, which can be called through `original` from then on.
///
/// # Safety
/// `f` is of the program mapped at `base`, of which nothing runs yet, and `ours` has the function's signature.
unsafe fn before(base: usize, f: &Function, ours: usize, original: &AtomicUsize, what: &str) -> Result<(), String> {
    // SAFETY: by contract; the bytes are compared.
    unsafe { xiaohu_native_loader::detour(base + f.rva, f.entry, f.rip_relative, ours, original) }.map_err(|e| format!("the engine: {what} at +{:#x}: {e}", f.rva))
}

/// Changes some bytes of the engine's code.
///
/// # Safety
/// `rva` is in the program mapped at `base`, and nobody runs that code now.
unsafe fn change(base: usize, rva: usize, old: &[u8], new: &[u8], what: &str) -> Result<(), String> {
    // SAFETY: by contract; the bytes are compared.
    unsafe { xiaohu_native_loader::patch(base + rva, old, new) }.map_err(|e| format!("the engine: {what} at +{rva:#x}: {e}"))
}

/// The same for what only keeps the engine from an error of its own, and on which nothing else of ours rests. Where a mod has changed the place already
/// (some mend the same errors), its change stays, and the game starts.
///
/// # Safety
/// As [`change`].
unsafe fn mend(base: usize, rva: usize, old: &[u8], new: &[u8], what: &str) -> Result<(), String> {
    // SAFETY: by contract; the bytes are compared.
    match unsafe { xiaohu_native_loader::patch(base + rva, old, new) } {
        Err(xiaohu_native_loader::DetourError::OtherCode(_)) => {
            tracing::warn!("the engine: {what}: something, a mod perhaps, has changed the place at +{rva:#x} before us; that stays, ours is left out");
            Ok(())
        }
        done => done.map_err(|e| format!("the engine: {what} at +{rva:#x}: {e}")),
    }
}

/// The calling thread's block of the program's thread-local data (nought: it has none).
pub(crate) fn thread_block() -> usize {
    let array: usize;
    // SAFETY: the thread's own pointer to its array of blocks.
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    match xiaohu_native_loader::title_tls_index() {
        // SAFETY: the array has a place for every module with such data.
        Some(slot) if array != 0 => unsafe { ((array + slot as usize * 8) as *const usize).read() },
        _ => 0,
    }
}

/// Puts all of them in place.
///
/// # Safety
/// The program of this build ([`crate::title::BUILD`]) is mapped at `base` and nothing of it runs yet; the settings are loaded.
pub unsafe fn install(base: usize) -> Result<(), String> {
    let hooks = places()?;
    // SAFETY: by contract.
    unsafe {
        ranges::install(base, hooks)?;
        tables::install(base, hooks)?;
        textures::install(base)?;
        small::install(base, hooks)?;
        corner_room::install(base);
        in_place::install(base);
        jobs::install(base)?;
        order::install(base, hooks)?;
        blocks::install(base);
        light_parts::install(base);
        light_halves::install(base);
        effects::install(base)?;
        first_person::install(base, hooks)?;
        view_angle::install(base)?;
        crowds::install(base, hooks)?;
        car_detail::install(base, hooks)?;
        rain_range::install(base, hooks)?;
        reflection_tiles::install(base, hooks)?;
        weathers::install(base)?;
        requests::install(base)?;
        uploads::install(base)?;
        object_room::install(base)?;
        shared_shader::install(base)?;
    }
    // (What saves the processor work and may be missing: none of it ends the start.)
    // SAFETY: by contract.
    unsafe {
        ray_scene::install(base);
        // (Before the next: both stand in the same place, and that one only fetches what this one gathers.)
        ray_gather::install(base);
        ray_ahead::install(base);
        lock_loop::install(base);
        queue_turn::install(base);
        one_shot::install(base);
        console_only::install(base);
        body_detail::install(base);
        water_rest::install(base);
        puddle_rest::install(base);
        probe_rest::install(base);
        gather_rest::install(base);
        mirror_rest::install(base);
        camera_place::install(base);
        wave_rest::install(base);
        fog_rest::install(base);
        cascade_rest::install(base);
        lamp_budget::install(base);
        sun_form::install(base);
        shadow_sharpness::install(base);
        crisp_shadows::install(base);
        sun_bias::install(base);
        sharp_shadows::install(base);
        aim_range::install(base);
        early_flush::install(base);
        gap::install(base);
        fast_shared_pages::install(base);
        water_clock::install(base);
        street_lamps::install(base, hooks.weather.map_or(0, |w| base + w.globals.clock));
        drawn_steps::install(base);
        world_fade::install(base);
        cpu_hotspots::install(base);
        hot_loops::install(base);
        hidden_wide::install(base);
        empty_effects::install(base);
        frame_heap::install(base);
        recording_blocks::install(base);
        wide_spare::install(base);
        instance_batch::install(base);
        mpmc_pause::install(base);
        coronas_batch::install(base);
        light_grids::install(base);
    }
    cutscene_bars::install(base);
    // SAFETY: by contract.
    unsafe { cutscene_question::install(base) };
    // SAFETY: by contract.
    unsafe { finer::install(base) };
    // SAFETY: by contract.
    unsafe { photos::install(base) };
    // (Ends of the game players met, kept from happening.)
    record_guard::install(crate::title::BUILD, base);
    record_room::install(crate::title::BUILD, base);
    instance_list::install(crate::title::BUILD, base);
    // SAFETY: by contract.
    unsafe { at_speed::install(base) };
    // SAFETY: by contract.
    unsafe {
        wait_events::install(base);
        title_ends::install(base);
        extra_guards::install(base);
        many_doors::install(base);
        lists_of_returns::install(base);
        sound_effects::install(base);
        vehicle_pools::install(base);
        stale_job::install(base);
        full_pool::install(base);
        bare_vehicle::install(base);
        parts_guard::install(base);
        save_wait::install(base);
        exit_game::install(base);
        mends::install(base);
        // (In this order: each of these goes by what the one before it has put in.)
        tree_change::install(base)?;
        let trees = tree_quality::install(base)?;
        model_detail::install(base, trees)?;
        gradient::install(base)?;
    }
    // SAFETY: all engine sites are still idle. Abort startup on a partial installation.
    unsafe { fast_sim::install(base)? };
    // SAFETY: as above. (Behind that one: its rates may stand at the same call, and then this takes none.)
    unsafe { far_beat::install(base) };
    // (These two only if they are asked for: `XIAOHU_NATIVE_WEATHER_FIX=1`, `XIAOHU_NATIVE_RAIN_FIX=1` or the setting.)
    weather::install(base);
    rain::install(base, weather::installed());
    let keep_yield = parts::KEEP_YIELD.is_in_place() && !parts::KEEP_YIELD.turns() && std::env::var_os("XIAOHU_NATIVE_PC_KEEP_YIELD").is_none();
    let sound_apart = std::env::var_os("XIAOHU_NATIVE_SOUND_APART").is_none();
    if let Some(line) = few_processors_line(
        xiaohu_native_core::processors::usable(),
        xiaohu_native_core::few::on_wine(),
        [
            ("XIAOHU_NATIVE_PC_JOB_SLEEP_SMALL", jobs::sleeps_at_once_by_few()),
            ("XIAOHU_NATIVE_PC_SHORT_JOBS_FIRST", order::short_jobs_by_few()),
            ("XIAOHU_NATIVE_PC_KEEP_YIELD", keep_yield),
            ("XIAOHU_NATIVE_SOUND_APART", sound_apart),
        ],
    ) {
        tracing::info!("{line}");
    }
    tracing::info!("the engine: every change is in place");
    Ok(())
}

/// One line for the log naming what is on by itself because this process has twelve usable processors or fewer (not on Wine).
fn few_processors_line(usable: usize, wine: bool, active: [(&str, bool); 4]) -> Option<String> {
    if !xiaohu_native_core::few::is_twelve_or_fewer(usable, wine) {
        return None;
    }
    let on: Vec<&str> = active.into_iter().filter_map(|(name, on)| on.then_some(name)).collect();
    (!on.is_empty()).then(|| format!("processors: {usable} usable (12 or fewer): on by themselves: {} (=0 turns each off)", on.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_names_what_is_on_for_twelve_usable_processors_or_fewer() {
        let all = [
            ("XIAOHU_NATIVE_PC_JOB_SLEEP_SMALL", true),
            ("XIAOHU_NATIVE_PC_SHORT_JOBS_FIRST", true),
            ("XIAOHU_NATIVE_PC_KEEP_YIELD", true),
            ("XIAOHU_NATIVE_SOUND_APART", true),
        ];
        assert_eq!(
            few_processors_line(12, false, all).as_deref(),
            Some("processors: 12 usable (12 or fewer): on by themselves: XIAOHU_NATIVE_PC_JOB_SLEEP_SMALL, XIAOHU_NATIVE_PC_SHORT_JOBS_FIRST, XIAOHU_NATIVE_PC_KEEP_YIELD, XIAOHU_NATIVE_SOUND_APART (=0 turns each off)")
        );
        let one_off = [all[0], all[1], ("XIAOHU_NATIVE_PC_KEEP_YIELD", false), all[3]];
        assert_eq!(
            few_processors_line(8, false, one_off).as_deref(),
            Some("processors: 8 usable (12 or fewer): on by themselves: XIAOHU_NATIVE_PC_JOB_SLEEP_SMALL, XIAOHU_NATIVE_PC_SHORT_JOBS_FIRST, XIAOHU_NATIVE_SOUND_APART (=0 turns each off)")
        );
        let none = all.map(|(name, _)| (name, false));
        assert_eq!(few_processors_line(12, false, none), None);
        assert_eq!(few_processors_line(13, false, all), None);
        assert_eq!(few_processors_line(20, false, all), None);
        assert_eq!(few_processors_line(12, true, all), None);
    }
}
