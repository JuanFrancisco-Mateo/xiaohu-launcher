//! `XIAOHU_PAIR_PACK`: a mesh program and its pixel program made as a pair that sends halves two
//! in a number, as the title's own programs do (`xiaohu_shader::emit::pair_pack`), so that more
//! groups of vertices fit a core of an NVIDIA card at a time.
//!
//! The choice belongs to a pipeline, not to a program: the same mesh program keeps its ordinary
//! code beside another pixel program, and in a pipeline without one. `HostPipeline::build_once`
//! and `root_for_stages` (which names the pipeline by its codes) ask [`pair`] with the ordinary
//! codes of the two stages and take both of what it gives, or neither. A pair is made once, kept
//! in the shader cache by the two codes it was made of, and is the same each time.
//!
//! What stays ordinary: pipelines without a pixel program (depth, shadows), the quad mask and lean
//! variants, a pair with a replaced program that has no build in `pair-pack/`, and a mesh program
//! with a build there whose pixel program has none: the pixel program made behind a mesh build
//! (`pack_pixel`) was refused by the host (`0x80070057`). Of two replaced ones the builds are taken
//! if they belong together.

use crate::pipeline::{Shader, Translated};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use xiaohu_shader::emit::HostShader;
use xiaohu_shader::emit::pair_pack::{self as packing, Form, Kept};

type Codes = [Arc<[u8]>; 2];

/// What the switch asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    Off,
    All(Form),
    /// Only pairs of which one program's hash begins so.
    Some(Form, Vec<String>),
}

fn asked_of(value: Option<&str>) -> Asked {
    let v = value.map_or("", str::trim).to_ascii_lowercase();
    match v.as_str() {
        "" | "0" | "off" | "false" | "no" => Asked::Off,
        "1" | "on" | "true" | "yes" => Asked::All(Form::Step),
        "all" => Asked::All(Form::Whole),
        v => {
            let (form, v) = match v.strip_prefix("all:") {
                Some(list) => (Form::Whole, list),
                None => (Form::Step, v),
            };
            let list: Vec<String> = v
                .split(',')
                .map(str::trim)
                .filter(|h| h.len() >= 4 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(str::to_owned)
                .collect();
            if list.is_empty() { Asked::Off } else { Asked::Some(form, list) }
        }
    }
}

/// Where nobody says: every half of every pair, on an NVIDIA card. Measured in the game on an RTX
/// 4070 with `XIAOHU_REPLACE_PAIR_HALVES`: -0.15 ms a frame in the city.
const BY_ITSELF: Asked = Asked::All(Form::Whole);

fn asked() -> &'static Asked {
    static ASKED: OnceLock<Asked> = OnceLock::new();
    ASKED.get_or_init(|| {
        let value = ["XIAOHU_PAIR_PACK", "VICTORY_PAIR_PACK"]
            .into_iter()
            .find_map(|name| std::env::var(name).ok().filter(|v| !v.trim().is_empty()));
        let Some(value) = value else {
            return if crate::shader_replace::on_nvidia() { BY_ITSELF } else { Asked::Off };
        };
        let asked = asked_of(Some(&value));
        if asked != Asked::Off && !crate::shader_replace::on_nvidia() {
            tracing::warn!("XIAOHU_PAIR_PACK ignored: it is for NVIDIA cards");
            return Asked::Off;
        }
        asked
    })
}

/// Whether the switch is on, on a card it is for: safe before the host device is there.
pub(crate) fn wanted() -> bool {
    *asked() != Asked::Off
}

/// Whether pairs are made: also asks that the pixel program can have its barycentrics.
fn enabled() -> bool {
    wanted() && !xiaohu_shader::emit::barycentrics_emulated()
}

/// What became of a pair, by the numbers of its two translations.
enum Known {
    /// It keeps its ordinary programs.
    Ordinary,
    Packed([Weak<[u8]>; 2]),
}

static KNOWN: RwLock<Option<HashMap<(u64, u64), Known>>> = RwLock::new(None);
/// The last pairs asked for: a pipeline asks twice, and pipelines of one pair come together.
static LAST: Mutex<VecDeque<Codes>> = Mutex::new(VecDeque::new());
const LAST_KEPT: usize = 16;
/// Pairs packed, kept as they are after a look, failed.
static COUNTS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

fn know(key: (u64, u64), known: Known) {
    let mut map = KNOWN.write().unwrap_or_else(|e| e.into_inner());
    map.get_or_insert_with(HashMap::new).insert(key, known);
}

/// Whether the pair has a build written by hand for the mesh program and none for the pixel
/// program. The pixel program made behind a mesh build (`pack_pixel`) was refused by the host
/// (`host mesh pipeline: refused ... 0x80070057`), so such pairs keep their ordinary programs:
/// the pairs that fit are the ones with builds by hand on both sides, or none.
fn mesh_only_build(mesh_build: bool, pixel_build: bool) -> bool {
    mesh_build && !pixel_build
}

/// The codes of the two stages of a mesh pipeline as a packed pair, if this pair is one. Each
/// stage: the shader, the translation the pipeline runs, whether that is a variant (quad mask,
/// lean), and its ordinary code.
pub(crate) fn pair(
    mesh: (&Shader, &Translated, bool, &Arc<[u8]>),
    pixel: (&Shader, &Translated, bool, &Arc<[u8]>),
) -> Option<Codes> {
    if !enabled() || mesh.2 || pixel.2 {
        return None;
    }
    // (After a refusal a pipeline runs a replaced program's translation: not that one.)
    let own = |s: &Shader, t: &Translated| s.translated().is_some_and(|own| std::ptr::eq(own, t));
    if !own(mesh.0, mesh.1) || !own(pixel.0, pixel.1) {
        return None;
    }
    let form = match asked() {
        Asked::Off => return None,
        Asked::All(form) | Asked::Some(form, _) => *form,
    };
    if let Asked::Some(_, list) = asked()
        && !list.iter().any(|h| mesh.0.hash.starts_with(h) || pixel.0.hash.starts_with(h))
    {
        return None;
    }
    let key = (mesh.1.code.id(), pixel.1.code.id());
    if let Some(known) = KNOWN.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&key)) {
        match known {
            Known::Ordinary => return None,
            Known::Packed(codes) => {
                if let (Some(ms), Some(ps)) = (codes[0].upgrade(), codes[1].upgrade()) {
                    return Some([ms, ps]);
                }
            }
        }
    }
    if mesh_only_build(mesh.1.replaced, pixel.1.replaced) {
        know(key, Known::Ordinary);
        return None;
    }
    let built = match (mesh.1.replaced, pixel.1.replaced) {
        (false, false) => None,
        (false, true) => Some(crate::shader_replace::pair_pack(&pixel.0.hash, "pixel", pixel.3)),
        (true, false) => unreachable!("refused above"),
        (true, true) => {
            let [ms, ps] = [(&mesh.0.hash, "mesh", mesh.3), (&pixel.0.hash, "pixel", pixel.3)]
                .map(|(hash, stage, code)| crate::shader_replace::pair_pack(hash, stage, code));
            if let (Some(ms), Some(ps)) = (ms, ps) {
                match packing::fits([mesh.3, ms], [pixel.3, ps]) {
                    Ok(()) => return Some(take(key, mesh.0, pixel.0, [ms.to_vec(), ps.to_vec()])),
                    Err(why) => {
                        tracing::debug!(mesh = %mesh.0.hash, pixel = %pixel.0.hash, ?why, "XIAOHU_PAIR_PACK: two packed builds that do not belong together");
                    }
                }
            }
            Some(None)
        }
    };
    let built = match built {
        Some(None) => {
            know(key, Known::Ordinary);
            return None;
        }
        Some(build) => build,
        None => None,
    };
    // Most pairs have nothing to win, which their signatures show.
    if built.is_none() && !packing::may_gain(mesh.3, pixel.3, form) {
        know(key, Known::Ordinary);
        return None;
    }
    let kept = crate::shader_cache::kept_pair(mesh.3, pixel.3, built, form == Form::Whole);
    let made = match kept.read() {
        Some(kept) => kept,
        None => {
            let zone = xiaohu_tracy::zone!("shader pair (halves two in a number)", "{} {}", mesh.0.hash, pixel.0.hash);
            let made = make((mesh.0, mesh.1, mesh.3), (pixel.0, pixel.1, pixel.3), built, form);
            drop(zone);
            match made {
                Ok(codes) => {
                    kept.write(Some(&codes));
                    Some(codes)
                }
                Err(Kept::No(why)) => {
                    tracing::debug!(mesh = %mesh.0.hash, pixel = %pixel.0.hash, why, "XIAOHU_PAIR_PACK: a pair keeps its programs");
                    kept.write(None);
                    None
                }
                Err(Kept::Failed(why)) => {
                    COUNTS[2].fetch_add(1, Relaxed);
                    tracing::warn!(mesh = %mesh.0.hash, pixel = %pixel.0.hash, why, "XIAOHU_PAIR_PACK: a pair could not be made, it keeps its programs");
                    None
                }
            }
        }
    };
    let Some([ms, ps]) = made else {
        COUNTS[1].fetch_add(1, Relaxed);
        know(key, Known::Ordinary);
        return None;
    };
    Some(take(key, mesh.0, pixel.0, [ms, ps]))
}

/// Remembers the two codes of a packed pair, and says so.
fn take(key: (u64, u64), mesh: &Shader, pixel: &Shader, [ms, ps]: [Vec<u8>; 2]) -> Codes {
    let codes: Codes = [Arc::from(ms), Arc::from(ps)];
    let first = COUNTS[0].fetch_add(1, Relaxed) == 0;
    if first {
        tracing::info!(
            mesh = %mesh.hash,
            pixel = %pixel.hash,
            "a mesh and a pixel program send halves two in a number (XIAOHU_PAIR_PACK)"
        );
    } else {
        tracing::debug!(mesh = %mesh.hash, pixel = %pixel.hash, "XIAOHU_PAIR_PACK: a packed pair");
    }
    know(key, Known::Packed([Arc::downgrade(&codes[0]), Arc::downgrade(&codes[1])]));
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.len() >= LAST_KEPT {
        last.pop_front();
    }
    last.push_back(codes.clone());
    codes
}

/// Makes the pair's codes, and checks that the host binds for each program what it binds for the
/// ordinary one.
fn make(
    mesh: (&Shader, &Translated, &[u8]),
    pixel: (&Shader, &Translated, &[u8]),
    built: Option<&[u8]>,
    form: Form,
) -> Result<[Vec<u8>; 2], Kept> {
    fn code(made: &HostShader) -> &[u8] {
        &made.dxil
    }
    let bound_alike = |made: &mut HostShader, t: &Translated| {
        let dxil = std::mem::take(&mut made.dxil);
        if *made == t.host { Ok(dxil) } else { Err(Kept::No("another binding")) }
    };
    match built {
        None => {
            let [mut ms, mut ps] =
                packing::pack(|| mesh.0.translate_apart(), || pixel.0.translate_apart(), code, form)?;
            Ok([bound_alike(&mut ms, mesh.1)?, bound_alike(&mut ps, pixel.1)?])
        }
        // (The interface the host binds is the translation's: only the code is the replacement's.)
        Some(build) if mesh.1.replaced => {
            let mut ps = packing::pack_pixel(mesh.2, build, || pixel.0.translate_apart(), code)?;
            Ok([build.to_vec(), bound_alike(&mut ps, pixel.1)?])
        }
        Some(build) => {
            let mut ms = packing::pack_mesh(|| mesh.0.translate_apart(), pixel.2, build, code)?;
            Ok([bound_alike(&mut ms, mesh.1)?, build.to_vec()])
        }
    }
}

/// The host refused a pipeline of `shaders`: if it ran a packed pair, that pair keeps its
/// ordinary programs from now on, and the pipeline can be made again.
pub(crate) fn give_up(shaders: &[Arc<Shader>]) -> bool {
    if !enabled() {
        return false;
    }
    let id = |stage| {
        let s = shaders.iter().find(|s| s.stage == stage)?;
        Some((s.translated()?.code.id(), s))
    };
    let (Some((m, ms)), Some((p, ps))) = (id("mesh"), id("pixel")) else {
        return false;
    };
    let packed = KNOWN
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|map| matches!(map.get(&(m, p)), Some(Known::Packed(_))));
    if packed {
        tracing::warn!(mesh = %ms.hash, pixel = %ps.hash, "XIAOHU_PAIR_PACK: the host refused this pair, it keeps its programs");
        know((m, p), Known::Ordinary);
    }
    packed
}

/// Said once when the start's pipelines are made.
pub(crate) fn log_summary() {
    if wanted() {
        let [packed, looked_at, failed] = [0, 1, 2].map(|i| COUNTS[i].load(Relaxed));
        tracing::info!(
            packed,
            looked_at,
            failed,
            "XIAOHU_PAIR_PACK: pairs of mesh and pixel programs that send halves two in a number so far (a pair \
             asked for again later counts again)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Asked, Form, asked_of, mesh_only_build};

    /// A mesh build with a translated pixel program is not made: the host refused those pairs.
    #[test]
    fn a_pixel_program_is_not_made_behind_a_mesh_build() {
        assert!(mesh_only_build(true, false));
        assert!(!mesh_only_build(false, false));
        assert!(!mesh_only_build(false, true));
        assert!(!mesh_only_build(true, true));
    }

    #[test]
    fn the_switch() {
        for off in [None, Some(""), Some("0"), Some(" off "), Some("xyz"), Some("12")] {
            assert_eq!(asked_of(off), Asked::Off, "{off:?}");
        }
        for on in ["1", "on", "TRUE"] {
            assert_eq!(asked_of(Some(on)), Asked::All(Form::Step), "{on}");
        }
        assert_eq!(asked_of(Some("ALL")), Asked::All(Form::Whole));
        assert_eq!(asked_of(Some("all:df4b")), Asked::Some(Form::Whole, vec!["df4b".to_owned()]));
        assert_eq!(
            asked_of(Some("090EFC0C, d6c4")),
            Asked::Some(Form::Step, vec!["090efc0c".to_owned(), "d6c4".to_owned()])
        );
    }
}
