//! `XIAOHU_EDITOR_PAINT_DIFF=1` (off by default): what sets a replayed car apart from the living
//! one it stands for. Reads only.
//!
//! On 27 Dec 2026 a silver sedan came back nearly black and a van with other lettering at every
//! scene, though the recorded colour, seed and tint were written into them. The title's rebuild
//! (`0x300240` -> `0x82c970`) rolls tint and colour byte anew out of the car's own seed, so the
//! rest must be chosen while the car is made. In a scene of the same session the living car still
//! exists, hidden: compared with its double it names the fields.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};

use super::{appearance, natives, paint, snapshot};

static ON: LazyLock<bool> = LazyLock::new(|| {
    matches!(
        std::env::var("XIAOHU_EDITOR_PAINT_DIFF").as_deref().map(str::trim),
        Ok("1" | "on" | "ON" | "true" | "TRUE")
    )
});
/// So many ticks after its paint a car has its look (the rebuild runs in the title's own time).
const AFTER_TICKS: u8 = 90;
const CARS_AT_MOST: u32 = 24;
const SHOWN_AT_MOST: usize = 120;
const VEHICLE_STRIDE: u32 = 0x100;
const ENTITY_SEED_OFF: usize = 0xF8;
/// The parts of a car that take part in its look: column, bytes read, name. In column 0x0D the
/// look lies at +0xF8 (a hash, a list, the preset at +0x140), put on by `0x3303f0`.
const PARTS: [(u32, usize, &str); 2] =
    [(paint::VEH_COL_PRESET_STATE, 0x700, "0x0d"), (paint::VEH_COL_PAINT_MODS, 0x520, "0x1e")];
static COMPARED: AtomicU32 = AtomicU32::new(0);

pub fn is_on() -> bool {
    *ON
}

/// Counts the ticks of one double; true once, when it is time to compare it.
pub fn is_due(ticks: &mut u8) -> bool {
    if *ticks >= AFTER_TICKS {
        return false;
    }
    *ticks += 1;
    *ticks == AFTER_TICKS
}

/// Where two equally long parts differ: `+offset:living>double`, and how many places do.
fn differences(living: &[u32], double: &[u32]) -> (usize, String) {
    let mut n = 0;
    let mut out = String::new();
    for (i, (a, b)) in living.iter().zip(double).enumerate() {
        if a == b {
            continue;
        }
        n += 1;
        if n <= SHOWN_AT_MOST {
            use std::fmt::Write as _;
            let _ = write!(out, "+{:x}:{a:x}>{b:x} ", i * 4);
        }
    }
    (n, out)
}

unsafe fn words(at: usize, bytes: usize) -> Vec<u32> {
    (0..bytes / 4).map(|i| unsafe { natives::read_u32(at + i * 4) }).collect()
}

/// The living car of this model and seed that is none of ours.
unsafe fn living_car(base: usize, model: u64, seed: u16, ours: &[usize]) -> Option<usize> {
    let hdr = unsafe {
        snapshot::read_pool_header_pub(base, snapshot::VEH_POOL_PTR_RVA, VEHICLE_STRIDE)
    }?;
    let marks = unsafe { std::slice::from_raw_parts(hdr.flags as *const u32, hdr.capacity as usize) };
    marks
        .iter()
        .enumerate()
        .filter(|(_, f)| (**f & hdr.active_mask) == hdr.active_mask)
        .map(|(slot, _)| hdr.storage + slot * hdr.stride as usize)
        .find(|&ent| {
            !ours.contains(&ent)
                && unsafe { *((ent + ENTITY_SEED_OFF) as *const u16) } == seed
                && unsafe { natives::entity_model_hash(base, ent) } == model
        })
}

/// # Safety
/// Script thread; `double` is a live vehicle of the title, `ours` all of the scene's own things.
pub unsafe fn compare(base: usize, puppet_id: u64, double: usize, seed: u16, ours: &[usize]) {
    if COMPARED.fetch_add(1, Ordering::Relaxed) >= CARS_AT_MOST {
        return;
    }
    let model = unsafe { natives::entity_model_hash(base, double) };
    let living = unsafe { living_car(base, model, seed, ours) };
    tracing::info!(
        puppet_id,
        model = format_args!("{model:#018x}"),
        seed = format_args!("{seed:#06x}"),
        living_found = living.is_some(),
        "scene-paint: a car beside the living one it stands for"
    );
    let Some(living) = living else {
        return;
    };
    let tell = |part: &str, a: &[u32], b: &[u32]| {
        let (places, at) = differences(a, b);
        tracing::info!(puppet_id, part, places, at, "scene-paint: differs");
    };
    tell("entity", &unsafe { words(living, VEHICLE_STRIDE as usize) }, &unsafe {
        words(double, VEHICLE_STRIDE as usize)
    });
    for (column, bytes, name) in PARTS {
        let part = |ent| unsafe { appearance::lookup_veh_component(base, ent, column, bytes) };
        match (part(living), part(double)) {
            (Some(a), Some(b)) => {
                tell(name, &unsafe { words(a, bytes) }, &unsafe { words(b, bytes) });
            }
            (a, b) => tracing::info!(
                puppet_id,
                part = name,
                living_has = a.is_some(),
                double_has = b.is_some(),
                "scene-paint: part missing or shorter than thought"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_car_is_compared_once_and_only_after_its_paint_had_time() {
        let mut ticks = 0;
        let due = (0..1000).filter(|_| is_due(&mut ticks)).count();
        assert_eq!((due, ticks), (1, AFTER_TICKS));
    }

    #[test]
    fn only_what_differs_is_told_with_its_place() {
        assert_eq!(differences(&[1, 2, 3], &[1, 9, 3]), (1, "+4:2>9 ".to_owned()));
        assert_eq!(differences(&[7; 4], &[7; 4]), (0, String::new()));
        assert_eq!(differences(&[0; 500], &[1; 500]).0, 500, "all are counted");
    }
}
