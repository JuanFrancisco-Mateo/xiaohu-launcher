//! `xiaohu-native-maker pc-program <the game's exe> <the PC program> [<the version's name>]`: makes the game's program into one Windows starts
//! (`xiaohu_native_pc::system::program`, docs/PC_SYSTEM.md). `xiaohu-native-maker textures-ahead ..` is for the starter alone: it unpacks the game's textures before anybody plays
//! (`xiaohu_native_pc::system::textures_ahead`). The new file belongs beside `xiaohu_native.dll`, in which it begins, and stays on this computer: it is the player's own game.
use std::path::Path;
use std::process::ExitCode;

use xiaohu_native_pc::system::program;
use xiaohu_native_pc::title;

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if let [what, given @ ..] = &arguments[..]
        && what == "textures-ahead"
    {
        return ExitCode::from(u8::try_from(xiaohu_native_pc::system::textures_ahead(given)).unwrap_or(1));
    }
    let (what, exe, out, name) = match &arguments[..] {
        [what, exe, out] => (what, exe, out, String::new()),
        [what, exe, out, name] => (what, exe, out, name.to_string_lossy().into_owned()),
        _ => {
            eprintln!("xiaohu-native-maker pc-program <the game's {}> <the PC program> [<the version's name>]", title::PROGRAM);
            return ExitCode::from(2);
        }
    };
    if what != "pc-program" {
        eprintln!("`{}`? There is only pc-program.", what.display());
        return ExitCode::from(2);
    }
    match make(exe.as_ref(), out.as_ref(), &name) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

/// Writes the program, unless it is there already.
fn make(exe: &Path, out: &Path, name: &str) -> Result<(), String> {
    let of = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    let bytes = std::fs::read(exe).map_err(|e| of(exe, e))?;
    let hash = blake3::hash(&bytes);
    if hash.to_hex().as_str() != title::BUILD {
        return Err(format!("{} is not the build of the game this is for (its BLAKE3 is {hash}, not {})", exe.display(), title::BUILD));
    }
    let made = program::make(&bytes, *hash.as_bytes(), name, &program::windows_has)?;
    println!("asks Windows for {} functions, us for {}", made.from_windows, made.from_us);
    if std::fs::read(out).is_ok_and(|there| there == made.bytes) {
        println!("{} is up to date", out.display());
        return Ok(());
    }
    // (Whole or not at all.)
    let new = out.with_extension("new");
    // (A virus scanner looks through a program of a hundred megabytes that is a moment old, and nobody may rename it meanwhile.)
    let patience = xiaohu_native_core::patience::Patience::of(std::time::Duration::from_secs(90));
    let written = std::fs::write(&new, &made.bytes).map_err(|e| of(&new, e));
    written.and_then(|()| patience.with(|| std::fs::rename(&new, out)).map_err(|e| of(out, e))).inspect_err(|_| {
        // (A hundred megabytes of no use to anybody.)
        let _ = std::fs::remove_file(&new);
    })?;
    println!("wrote {} ({} bytes)", out.display(), made.bytes.len());
    Ok(())
}
