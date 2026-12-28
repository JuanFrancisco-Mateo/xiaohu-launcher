//! `translate --pairs`: the pairs of mesh and pixel programs that send halves two in a number
//! (`XIAOHU_PAIR_PACK`, `xiaohu_shader::emit::pair_pack`), made offline, for benches and checks.
//!
//! Each line of the list names a mesh and a pixel program by the hashes a run's log gives them.
//! For a replaced pixel program two files follow: its ordinary build and the one of `pair-pack/`.
//! `#` begins a remark. `XIAOHU_PAIR_PACK=all` makes the form with every half.

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::Path;
use xiaohu_shader::emit::HostShader;
use xiaohu_shader::emit::pair_pack::{self as packing, Form, Kept};
use xiaohu_shader::emit::validator::Validator;

use crate::shader::{MAX_FILE, sources};

/// A line of the list.
#[derive(Debug, PartialEq, Eq)]
struct Line<'a> {
    mesh: &'a str,
    pixel: &'a str,
    /// The two builds of a replaced pixel program.
    builds: Option<[&'a str; 2]>,
}

fn lines(text: &str) -> Vec<Line<'_>> {
    text.lines()
        .filter_map(|l| {
            let mut words = l.split('#').next()?.split([',', ' ', '\t']).filter(|w| !w.is_empty());
            let (mesh, pixel) = (words.next()?, words.next()?);
            let builds = match (words.next(), words.next()) {
                (Some(a), Some(b)) => Some([a, b]),
                _ => None,
            };
            Some(Line { mesh, pixel, builds })
        })
        .collect()
}

/// Makes the pairs of `list` from the containers in `paths`, writes both codes of each before
/// and after to `out`, and says a line for each.
pub(crate) fn run(paths: &[std::path::PathBuf], list: &Path, out: &Path, validate: bool) -> Result<()> {
    let text = std::fs::read_to_string(list).with_context(|| list.display().to_string())?;
    let lines = lines(&text);
    std::fs::create_dir_all(out)?;
    let mut programs: HashMap<String, Vec<u8>> = HashMap::new();
    let asked = |hash: &str| lines.iter().any(|l| l.mesh == hash || l.pixel == hash);
    for root in paths {
        for entry in walkdir::WalkDir::new(root).into_iter().filter_map(Result::ok) {
            if !entry.file_type().is_file() || entry.metadata().map_or(0, |m| m.len()) > MAX_FILE {
                continue;
            }
            let Ok(data) = std::fs::read(entry.path()) else { continue };
            for source in sources(&data) {
                let Some(bytes) = source.bytes() else { continue };
                let hash = blake3::hash(&bytes).to_hex()[..16].to_owned();
                if asked(&hash) {
                    programs.entry(hash).or_insert_with(|| bytes.into_owned());
                }
            }
        }
    }
    let all = std::env::var("XIAOHU_PAIR_PACK").is_ok_and(|v| v.trim().to_ascii_lowercase().starts_with("all"));
    let form = if all { Form::Whole } else { Form::Step };
    let mut validator = if validate {
        Some(Validator::load(Validator::default_path().as_deref()).map_err(anyhow::Error::msg)?)
    } else {
        None
    };
    for line in &lines {
        let name = format!("{} {}", line.mesh, line.pixel);
        let (Some(mesh), Some(pixel)) = (programs.get(line.mesh), programs.get(line.pixel)) else {
            println!("{name}  not found");
            continue;
        };
        let translate = |c: &[u8]| xiaohu_shader::emit::translate(c).map_err(|e| e.to_string());
        let old = translate(mesh).and_then(|ms| Ok([ms, translate(pixel)?]));
        let [old_mesh, old_pixel] = match old {
            Ok(old) => old,
            Err(e) => {
                println!("{name}  does not translate: {e}");
                continue;
            }
        };
        let mut before = [old_mesh.dxil.clone(), old_pixel.dxil.clone()];
        let made = match line.builds {
            None => packing::pack(|| translate(mesh), || translate(pixel), |t: &HostShader| &t.dxil[..], form)
                .and_then(|[ms, ps]| Ok([same_bindings(ms, &old_mesh)?, same_bindings(ps, &old_pixel)?])),
            Some([ordinary, packed]) => {
                before[1] = std::fs::read(ordinary).with_context(|| ordinary.to_owned())?;
                let packed = std::fs::read(packed).with_context(|| packed.to_owned())?;
                packing::pack_mesh(|| translate(mesh), &before[1], &packed, |t: &HostShader| &t.dxil[..])
                    .and_then(|ms| Ok([same_bindings(ms, &old_mesh)?, packed]))
            }
        };
        let may = packing::may_gain(&before[0], &before[1], form);
        let after = match made {
            Ok(after) => after,
            Err(Kept::No(why)) => {
                println!("{name}  keeps its programs: {why} (worth a look: {may})");
                continue;
            }
            Err(Kept::Failed(why)) => {
                println!("{name}  FAILED: {why}");
                continue;
            }
        };
        let mut said = String::new();
        for (form, codes) in [("old", before), ("new", after)] {
            for (stage, mut code) in ["mesh", "pixel"].into_iter().zip(codes) {
                if let Some(v) = validator.as_mut()
                    && let Err(e) = v.validate(&mut code)
                {
                    said += &format!("; {form} {stage} INVALID: {e}");
                }
                std::fs::write(out.join(format!("{}.{}.{form}.{stage}.dxil", line.mesh, line.pixel)), &code)?;
            }
        }
        println!("{name}  packed (worth a look: {may}){said}");
    }
    Ok(())
}

/// The code of `made`, if the host binds for it what it binds for `old`.
fn same_bindings(mut made: HostShader, old: &HostShader) -> Result<Vec<u8>, Kept> {
    let code = std::mem::replace(&mut made.dxil, old.dxil.clone());
    if made == *old { Ok(code) } else { Err(Kept::No("another binding")) }
}

#[cfg(test)]
mod tests {
    use super::{Line, lines};

    #[test]
    fn a_list_of_pairs() {
        let text = "# mesh pixel\n0a2e,19ac a.dxil b.dxil # replaced\n\n090e 823f\nlonely\n";
        assert_eq!(
            lines(text),
            [
                Line { mesh: "0a2e", pixel: "19ac", builds: Some(["a.dxil", "b.dxil"]) },
                Line { mesh: "090e", pixel: "823f", builds: None },
            ]
        );
    }
}
