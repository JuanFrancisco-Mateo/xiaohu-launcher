//! Faults of the title's own picture, title build 1.0.2.1 only: `XIAOHU_TITLE_LOOKS` (alias
//! `VICTORY_TITLE_LOOKS`), off by default. `1` is all of them, names with commas between them only those.
//!
//! - `nearby`: flowers and other small things near the player are gone for single frames, also with the
//!   camera still ([`nearby`]).
//! - `photos`: photos taken with the phone have a white veil above 30 frames a second ([`photos`]).
//! - `glass`: windows are black when they are seen from under water ([`glass`]).
//! - `light`: surfaces keep light that never was after a change of the picture's settings ([`light`]).
//!
//! The findings are in `CREDITS.md`. Each was read again in the title here; the code is our own.

mod glass;
mod light;
mod nearby;
mod photos;

use xiaohu_loader::DetourError;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "XIAOHU_TITLE_LOOKS";
const SWITCH_ALIAS: &str = "VICTORY_TITLE_LOOKS";

/// Code of the title's that a mend relies on or changes.
type Site = (usize, &'static [u8]);

struct Mend {
    name: &'static str,
    does: &'static str,
    sites: &'static [Site],
    /// Changes the title.
    ///
    /// # Safety
    /// The image is mapped at the address given and never unmapped, every site was compared, and no title
    /// thread runs yet.
    place: unsafe fn(usize) -> Result<(), DetourError>,
}

const MENDS: [Mend; 4] = [nearby::MEND, photos::MEND, glass::MEND, light::MEND];

/// Whether `name` is asked for by the switch's value.
fn wanted(value: &str, name: &str) -> bool {
    let value = xiaohu_core::switch::unquoted(value.trim()).trim();
    match xiaohu_core::switch::on_off(value) {
        Some(on) => on,
        None => value.split(',').any(|word| word.trim().eq_ignore_ascii_case(name)),
    }
}

/// Puts in what is asked for, when the image (BLAKE3 `blake3_hex` at `base`) is the retail build. A line
/// in the log for each.
///
/// # Safety
/// `base` is the mapped title image, never unmapped; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let Ok(value) = std::env::var(SWITCH).or_else(|_| std::env::var(SWITCH_ALIAS)) else { return };
    let known = |word: &str| MENDS.iter().any(|mend| mend.name.eq_ignore_ascii_case(word));
    for word in crate::title_ends::unknown_words(&value, known) {
        tracing::warn!("title looks: {SWITCH} names nothing by \"{word}\"");
    }
    for mend in MENDS.iter().filter(|mend| wanted(&value, mend.name)) {
        if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
            tracing::info!("title looks: not for this build (1.0.2.1 only), nothing changed");
            return;
        }
        let other = mend.sites.iter().find(|(at, code)| {
            // SAFETY: inside the retail image, by its hash.
            unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) != *code }
        });
        if let Some((at, _)) = other {
            tracing::warn!("title looks: {} left alone, title+{at:#x} is not the code expected", mend.name);
            continue;
        }
        // SAFETY: the retail image; its sites were compared, and nothing runs yet, by contract.
        match unsafe { (mend.place)(base) } {
            Ok(()) => tracing::info!("title looks: {}", mend.does),
            Err(e) => tracing::warn!("title looks: {} left alone: {e}", mend.name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_put_in_unasked() {
        for off in ["", "0", "off", "nothing"] {
            assert!(MENDS.iter().all(|mend| !wanted(off, mend.name)), "{off:?}");
        }
        assert!(MENDS.iter().all(|mend| wanted("1", mend.name)));
        let named: Vec<_> = MENDS.iter().filter(|mend| wanted("Glass, nearby", mend.name)).map(|m| m.name).collect();
        assert_eq!(named, ["nearby", "glass"]);
        let known = |word: &str| MENDS.iter().any(|mend| mend.name.eq_ignore_ascii_case(word));
        assert_eq!(crate::title_ends::unknown_words("Glass, near ,", known), ["near"]);
        assert!(crate::title_ends::unknown_words("1", known).is_empty());
    }
}
