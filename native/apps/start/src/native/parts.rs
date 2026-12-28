//! What comes with the package and lies in the folder `native`: the engine and the program that makes the game's; and the runtimes of Microsoft's
//! the game's program asks for.

use std::path::Path;

use anyhow::{Context, Result, bail};

/// The program that makes the game's.
pub(super) const MAKER: &str = "xiaohu-native-maker.exe";
const LIBRARY: &str = "xiaohu_native.dll";
/// The version of Direct3D's runtime the game's program asks Windows for (the engine's `system::program`): with a file of another, Windows makes no
/// device.
const DIRECT3D: u32 = 620;
/// Where the package has it, from this program's folder: its own, or Classic's.
const RUNTIMES: [&str; 2] = ["D3D12", r"..\release\D3D12"];
const CORE: &str = "D3D12Core.dll";
const LICENSE: &str = "microsoft-d3d12-license.txt";

/// Whether all of it is there, with Direct3D's runtime put in its place where it is not yet. What was done, in words.
pub(super) fn there(folder: &Path) -> Result<Vec<String>> {
    if let Some(missing) = [LIBRARY, MAKER].into_iter().find(|name| !folder.join(name).is_file()) {
        bail!("{} lacks {missing}: unpack the whole package again", folder.display());
    }
    let beside = folder.parent().context("this program's folder")?;
    let to = folder.join("D3D12");
    let right = |file: &Path| std::fs::read(file).ok().filter(|core| crate::agility::agility_version(core) == Some(DIRECT3D));
    if right(&to.join(CORE)).is_some() {
        return Ok(Vec::new());
    }
    let ours = RUNTIMES.iter().find_map(|at| Some((beside.join(at), right(&beside.join(at).join(CORE))?)));
    let Some((from, core)) = ours else { bail!("Microsoft's {CORE} 1.{DIRECT3D} is not there (looked for in D3D12 beside xiaohu-native.exe). Unpack the release zip again") };
    std::fs::create_dir_all(&to).with_context(|| format!("making {}", to.display()))?;
    if let Ok(license) = std::fs::read(from.join(LICENSE)) {
        super::put(&to.join(LICENSE), &license).with_context(|| format!("writing {}", to.display()))?;
    }
    super::put(&to.join(CORE), &core).with_context(|| format!("writing {}", to.display()))?;
    Ok(vec![format!("Direct3D's runtime 1.{DIRECT3D} put into {}", to.display())])
}

/// Microsoft's C++ runtime, which the game's program asks Windows for by name.
const CPP: [&str; 3] = ["vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll"];

/// Where Windows (`system`) lacks a file of that runtime, the copy that came with the game (`game`: its folder) goes beside the game's program.
/// Those put there.
pub(super) fn cpp_runtime(folder: &Path, game: &Path, system: &Path) -> Result<Vec<&'static str>> {
    let mut put = Vec::new();
    for name in CPP {
        let to = folder.join(name);
        if system.join(name).is_file() || to.is_file() {
            continue;
        }
        let bytes = std::fs::read(game.join(name))
            .with_context(|| format!("neither Windows nor the game's folder has {name}; Microsoft's Visual C++ Redistributable (x64) brings it"))?;
        super::put(&to, &bytes).with_context(|| format!("writing {}", to.display()))?;
        put.push(name);
    }
    Ok(put)
}

#[cfg(test)]
mod tests {
    use super::super::tests::Scratch;
    use super::*;

    #[test]
    fn the_runtime_is_taken_from_where_the_package_has_it() {
        let at = Scratch::new("parts");
        let folder = at.0.join("target/native/native");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(LIBRARY), "").unwrap();
        assert!(there(&folder).unwrap_err().to_string().contains(MAKER));
        std::fs::write(folder.join(MAKER), "").unwrap();
        assert!(there(&folder).unwrap_err().to_string().contains(CORE));
        let classic = at.0.join("target/release/D3D12");
        std::fs::create_dir_all(&classic).unwrap();
        // (An older one of somebody's in the place of ours is none.)
        std::fs::create_dir_all(folder.join("D3D12")).unwrap();
        std::fs::write(folder.join("D3D12").join(CORE), crate::agility::tests::fixed(1, 614)).unwrap();
        std::fs::write(classic.join(CORE), crate::agility::tests::fixed(1, DIRECT3D)).unwrap();
        assert_eq!(there(&folder).unwrap().len(), 1);
        assert_eq!(std::fs::read(folder.join("D3D12").join(CORE)).unwrap(), crate::agility::tests::fixed(1, DIRECT3D));
        assert!(there(&folder).unwrap().is_empty());
    }

    #[test]
    fn the_games_own_runtime_stands_in_for_a_missing_one() {
        let at = Scratch::new("cpp");
        let [folder, game, system] = ["native", "game", "system"].map(|name| at.0.join(name));
        [&folder, &game, &system].into_iter().for_each(|f| std::fs::create_dir_all(f).unwrap());
        assert!(cpp_runtime(&folder, &game, &system).unwrap_err().to_string().contains("Redistributable"));
        std::fs::write(system.join(CPP[0]), "").unwrap();
        CPP[1..].iter().for_each(|name| std::fs::write(game.join(name), "its own").unwrap());
        assert_eq!(cpp_runtime(&folder, &game, &system).unwrap(), CPP[1..]);
        assert!(cpp_runtime(&folder, &game, &system).unwrap().is_empty());
    }
}
