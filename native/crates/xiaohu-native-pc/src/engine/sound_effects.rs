//! High-FPS audio-bus effect lifetime guard (`XIAOHU_NATIVE_SOUND_EFFECTS=1`, off by default).
//!
//! Above 60 FPS the title's command queue can deliver an audio-bus effect free order before an
//! in-flight attach/use order, causing either an audio-thread use-after-free crash or permanent loss
//! of a lasting bus reverb/filter until restart. Tracks lasting and detached effects so lasting
//! effects are never freed and freed effects are never reattached.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

const SWITCH: &str = "XIAOHU_NATIVE_SOUND_EFFECTS";
const KNOWN_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

const fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut i = 0;
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u64).wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    hash
}

const TAKES_OFF: (usize, usize, u64) = (0x7_ACD0, 6, 0x8f01_0f00_e3b4_ee83);
const PUTS: (usize, usize, u64) = (0x7_BAA0, 5, 0x46f5_a6ae_9142_c3da);
const PUTS_FOR_GOOD: (usize, usize, u64) = (0x196_B920, 8, 0x0c01_2e7f_c02b_6c83);

const KNOWN: [(usize, usize, u64); 4] = [
    (TAKES_OFF.0, 44, 0x61c1_f750_6477_ea6e),
    (PUTS.0, 38, 0x1d13_962c_d2c6_f028),
    (PUTS_FOR_GOOD.0, 23, 0xf65f_7611_e633_c454),
    (PUTS_FOR_GOOD.0 + 0x20, 44, 0xf5b4_4caf_8dd9_1d03),
];

const PLACES: usize = 36;
const EFFECTS: usize = 0x508;

static THE_TITLES: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static DID: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[derive(Default)]
struct Alive {
    lasting: BTreeSet<usize>,
    aside: BTreeSet<usize>,
}

static ALIVE: Mutex<Alive> = Mutex::new(Alive { lasting: BTreeSet::new(), aside: BTreeSet::new() });

impl Alive {
    fn taken_off(&mut self, effect: usize, frees: bool) -> bool {
        let lasts = self.lasting.contains(&effect);
        if !frees && !lasts {
            self.aside.insert(effect);
        }
        frees && !lasts
    }

    fn put(&mut self, effect: usize, begins: bool) -> bool {
        let aside = self.aside.remove(&effect);
        begins || aside || self.lasting.contains(&effect)
    }
}

fn alive<R>(f: impl FnOnce(&mut Alive) -> R) -> R {
    f(&mut ALIVE.lock().unwrap_or_else(PoisonError::into_inner))
}

fn did(which: usize, what: &str) {
    let times = DID[which].fetch_add(1, Ordering::Relaxed) + 1;
    if times.is_power_of_two() {
        tracing::info!(times, "sound_effects: {what}");
    }
}

extern "system" fn takes_off(bus: usize, place: i32, frees: u8) {
    let at = usize::try_from(place).ok().filter(|&p| p < PLACES).map(|p| bus + EFFECTS + 8 * p);
    // SAFETY: live title bus structure slot read identically by the original function.
    let effect = at.map_or(0, |at| unsafe { (at as *const usize).read_volatile() });
    let may = effect == 0 || alive(|a| a.taken_off(effect, frees != 0));
    if frees != 0 && !may {
        did(0, "prevented freeing a lasting audio-bus effect");
    }
    // SAFETY: trampoline stored by `xiaohu_native_loader::detour` before execution.
    let title: extern "system" fn(usize, i32, u8) = unsafe { std::mem::transmute(THE_TITLES[0].load(Ordering::Acquire)) };
    title(bus, place, if may { frees } else { 0 });
}

extern "system" fn puts(bus: usize, place: i32, effect: usize, channels: usize, begins: u8) {
    let there = effect == 0 || alive(|a| a.put(effect, begins != 0));
    if !there {
        did(1, "blocked reattaching a freed audio-bus effect");
    }
    // SAFETY: trampoline stored by `xiaohu_native_loader::detour`.
    let title: extern "system" fn(usize, i32, usize, usize, u8) = unsafe { std::mem::transmute(THE_TITLES[1].load(Ordering::Acquire)) };
    title(bus, place, if there { effect } else { 0 }, channels, begins);
}

extern "system" fn puts_for_good(bus: usize, place: i32, effect: usize, channels: u32) {
    if effect != 0 {
        alive(|a| a.lasting.insert(effect));
    }
    // SAFETY: trampoline stored by `xiaohu_native_loader::detour`.
    let title: extern "system" fn(usize, i32, usize, u32) = unsafe { std::mem::transmute(THE_TITLES[2].load(Ordering::Acquire)) };
    title(bus, place, effect, channels);
}

/// # Safety
/// `base` is the mapped retail 1.0.2.1 image and no title thread runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    if base == 0 {
        return Err("sound_effects: null image base".into());
    }
    for (rva, len, want) in KNOWN {
        // SAFETY: read-only verification of mapped image code.
        let bytes = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) };
        if fnv1a(bytes) != want {
            return Err(format!("sound_effects: unexpected code at +{rva:#x}"));
        }
    }
    let hooks = [
        (PUTS_FOR_GOOD, puts_for_good as *const () as usize, &THE_TITLES[2]),
        (TAKES_OFF, takes_off as *const () as usize, &THE_TITLES[0]),
        (PUTS, puts as *const () as usize, &THE_TITLES[1]),
    ];
    let mut entries = Vec::with_capacity(hooks.len());
    for ((rva, len, want), hook, title) in hooks {
        // SAFETY: read-only verification of prologue bytes.
        let bytes = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) };
        if fnv1a(bytes) != want {
            return Err(format!("sound_effects: unexpected prologue at +{rva:#x}"));
        }
        entries.push((rva, bytes.to_vec(), hook, title));
    }
    for (rva, entry, hook, title) in entries {
        // SAFETY: verified retail prologues with matching C ABI signatures; no title code runs yet.
        unsafe { xiaohu_native_loader::detour(base + rva, &entry, &[], hook, title) }
            .map_err(|e| format!("sound_effects detour +{rva:#x}: {e}"))?;
    }
    Ok(())
}

/// # Safety
/// `base` is the mapped retail 1.0.2.1 image and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    if crate::title::BUILD != KNOWN_BUILD {
        tracing::warn!("the engine: sound_effects skipped: unknown build");
        return;
    }
    // SAFETY: by contract.
    match unsafe { place(base) } {
        Ok(()) => tracing::info!("the engine: high-FPS audio-bus effect lifetime guard active ({SWITCH}=1)"),
        Err(why) => tracing::warn!("the engine: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lasting_effects_are_never_freed_and_freed_effects_never_reattach() {
        let mut a = Alive::default();
        assert!(a.put(0x10, true));
        assert!(!a.taken_off(0x10, false));
        assert!(a.put(0x10, false));
        assert!(a.taken_off(0x10, true));
        assert!(!a.put(0x10, false), "must reject freed effect");
        assert!(a.put(0x10, true), "new allocation at reused address allowed");
        a.lasting.insert(0x20);
        assert!(!a.taken_off(0x20, true));
        assert!(a.put(0x20, false) && !a.taken_off(0x20, false) && a.put(0x20, false));
        assert!(a.aside.is_empty());
    }
}
