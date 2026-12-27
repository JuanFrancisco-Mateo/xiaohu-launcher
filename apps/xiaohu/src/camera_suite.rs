//! The camera suite: the replay editor that lies in `camera-suite` beside the start scripts, and
//! `XIAOHU_CAMERA_SUITE` (off), the one switch for it.
//!
//! On, and the folder there and made for this program: its DLL is loaded before the mods of the player
//! ([`crate::mods::load_mods`]), and the five switches it needs count as on where they say nothing themselves
//! (`xiaohu_core::mod_api::asked`): `XIAOHU_MOD_HOST_API`, `XIAOHU_EDITOR_SCENE`, `XIAOHU_EDITOR_SCENE_POSE`,
//! `XIAOHU_EDITOR_SCENE_THEATRE` and `XIAOHU_EDITOR_TITLE_CAMERA`. Anything else: nothing is loaded and nothing
//! switched on, the log says why in one line and the player gets the reason on the screen; the game runs as without it.
//!
//! "Made for this program" is asked of `suite.txt` in the folder, before the DLL is touched. Both sides hold a copy
//! of `include/xiaohu_mod_api_v4.h`; its structs go from one to the other, and a struct of another shape would be
//! read wrongly. `api=` there is [`fingerprint`] of the copy the DLL was built with.

use std::path::{Path, PathBuf};

const FOLDER: &str = "camera-suite";
const DLL: &str = "ReplayEditor.dll";
const INFO: &str = "suite.txt";
const HEADER: &str = include_str!("../../../include/xiaohu_mod_api_v4.h");

/// What was found of the suite, asked for by the switch.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    Ready(PathBuf),
    /// No folder with the DLL in it.
    Missing,
    /// The folder is there, but not whole: no `suite.txt`, or a DLL of another size than it says.
    Damaged,
    /// Made for another version of this program.
    Other,
}

impl Found {
    fn notice(&self) -> Option<&'static str> {
        match self {
            Self::Ready(_) => None,
            Self::Missing => Some("camera_suite.missing"),
            Self::Damaged => Some("camera_suite.damaged"),
            Self::Other => Some("camera_suite.other_version"),
        }
    }
}

/// FNV-1a (32 bits) of a C header's code: comments and white space do not count, so that a word of explanation
/// changes nothing. `tools/stage-suite.ps1` of the editor and `scripts/camera-suite.ps1` reckon the same.
fn fingerprint(header: &str) -> u32 {
    let mut hash = 0x811c_9dc5_u32;
    let mut rest = header.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let end = if rest.starts_with(b"/*") {
            Some(memchr::memmem::find(&rest[2..], b"*/").map_or(rest.len(), |at| at + 4))
        } else if rest.starts_with(b"//") {
            Some(memchr::memchr(b'\n', rest).unwrap_or(rest.len()))
        } else {
            None
        };
        if let Some(end) = end {
            rest = &rest[end..];
            continue;
        }
        if byte > b' ' {
            hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        }
        rest = after;
    }
    hash
}

fn line<'a>(info: &'a str, name: &str) -> Option<&'a str> {
    info.lines().find_map(|l| l.trim().strip_prefix(name)?.strip_prefix('=')).map(str::trim)
}

/// The first of `folders` that holds the suite, looked at as far as can be without loading it.
fn find(folders: &[PathBuf], ours: u32) -> Found {
    let Some(folder) = folders.iter().find(|f| f.join(DLL).is_file()) else {
        return Found::Missing;
    };
    let dll = folder.join(DLL);
    let Ok(info) = std::fs::read_to_string(folder.join(INFO)) else {
        return Found::Damaged;
    };
    let theirs = line(&info, "api").and_then(|v| u32::from_str_radix(v, 16).ok());
    let size = line(&info, "dll_bytes").and_then(|v| v.parse::<u64>().ok());
    if theirs.is_none() || size.is_none() || std::fs::metadata(&dll).ok().map(|m| m.len()) != size {
        return Found::Damaged;
    }
    if theirs != Some(ours) {
        return Found::Other;
    }
    Found::Ready(dll)
}

/// Where the folder can lie, for a program at `exe`: in the folder of the start scripts of a release (two above
/// `target\release`), else beside the program or above it.
fn folders(exe: &Path) -> Vec<PathBuf> {
    let Some(bin) = exe.parent() else { return Vec::new() };
    let mut out = Vec::new();
    if bin.ends_with(Path::new("target").join("release"))
        && let Some(top) = bin.parent().and_then(Path::parent)
    {
        out.push(top.join(FOLDER));
    }
    out.push(bin.join(FOLDER));
    out.extend(bin.parent().map(|above| above.join(FOLDER)));
    out
}

/// The DLL to load, if the player has the suite on and it can be used; its switches count as on from here.
/// Called once, before any mod is loaded: the first look at one of the switches fixes it.
pub fn take() -> Option<PathBuf> {
    if !xiaohu_core::switch::on_either("XIAOHU_CAMERA_SUITE", "VICTORY_CAMERA_SUITE") {
        return None;
    }
    let looked_in = std::env::current_exe().map(|exe| folders(&exe)).unwrap_or_default();
    let found = find(&looked_in, fingerprint(HEADER));
    if let Some(key) = found.notice() {
        tracing::warn!(
            ?found,
            looked_in = ?looked_in,
            "camera suite: not started, the game runs without it (XIAOHU_CAMERA_SUITE)"
        );
        tell(xiaohu_core::i18n::text(key).to_owned());
        return None;
    }
    let Found::Ready(dll) = found else { return None };
    xiaohu_core::mod_api::start_camera_suite();
    tracing::info!("camera suite: on (XIAOHU_CAMERA_SUITE)");
    Some(dll)
}

/// Whether `path` is the suite's DLL, as [`take`] gave it.
pub fn is_it(path: &Path) -> bool {
    path.parent().and_then(Path::file_name).is_some_and(|n| n == FOLDER) && path.file_name().is_some_and(|n| n == DLL)
}

/// The editor's DLL in a `mods` folder unloads itself without a word when the host API is off: said here instead.
pub fn note_copy_in_mods(path: &Path) {
    if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(DLL)) && !*xiaohu_core::mod_api::ENABLED {
        tracing::warn!("camera suite: a copy of {DLL} in a mods folder does nothing while XIAOHU_CAMERA_SUITE is off");
        eprintln!("{DLL} is in a mods folder, but the camera suite is off: switch it on in the launcher (Mods) or the F1 menu.");
    }
}

/// Windows would not load the DLL.
pub fn failed(code: u32) {
    tell(xiaohu_core::i18n::format("camera_suite.not_loaded", &[&code]));
}

/// Said in the console window and, once there is a picture, on it.
fn tell(text: String) {
    eprintln!("{text}");
    xiaohu_gpu::overlay::show_notice_once_seen(text, std::time::Duration::from_secs(15));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_code_of_the_header_counts() {
        let one = fingerprint("struct A { int b; }; /* what it is */\n// more\nint c;");
        assert_eq!(one, fingerprint("struct A {\r\n\tint b;\r\n};\r\nint c; // other words\r\n"));
        assert_ne!(one, fingerprint("struct A { int b, d; }; int c;"));
        // The published values of FNV-1a: the scripts are held against the same.
        assert_eq!(fingerprint(""), 0x811c_9dc5);
        assert_eq!(fingerprint("foobar"), 0xbf9c_f968);
        // Comments that never end.
        for open in ["foobar /* x", "foobar //", "foobar /*"] {
            assert_eq!(fingerprint(open), 0xbf9c_f968, "{open}");
        }
    }

    #[test]
    fn the_suite_is_taken_only_whole_and_made_for_this_program() {
        let root = std::env::temp_dir().join(format!("xiaohu-camera-suite-{}", std::process::id()));
        let suite = root.join(FOLDER);
        std::fs::create_dir_all(&suite).unwrap();
        let look = || find(&[root.join("not-there"), suite.clone()], 0x12ab);
        assert_eq!(look(), Found::Missing);
        std::fs::write(suite.join(DLL), b"12345").unwrap();
        assert_eq!(look(), Found::Damaged, "no suite.txt");
        let info = |text: &str| std::fs::write(suite.join(INFO), text).unwrap();
        info("version=1\r\napi=000012ab\r\ndll_bytes=5\r\n");
        assert_eq!(look(), Found::Ready(suite.join(DLL)));
        info("api=000012ab\ndll_bytes=6\n");
        assert_eq!(look(), Found::Damaged, "cut short");
        info("api=000012ac\ndll_bytes=5\n");
        assert_eq!(look(), Found::Other);
        info("dll_bytes=5\n");
        assert_eq!(look(), Found::Damaged, "says nothing of the program");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn every_reason_has_its_words() {
        for found in [Found::Missing, Found::Damaged, Found::Other] {
            let key = found.notice().unwrap();
            assert!(xiaohu_core::i18n::lookup(key).is_some(), "{key}");
        }
        assert!(xiaohu_core::i18n::lookup("camera_suite.not_loaded").is_some());
        assert_eq!(Found::Ready(PathBuf::new()).notice(), None);
    }

    #[test]
    fn a_release_is_looked_at_where_its_start_scripts_are() {
        let top = Path::new("game");
        let exe = top.join("target").join("release").join("victory.exe");
        assert_eq!(folders(&exe).first(), Some(&top.join(FOLDER)));
        assert_eq!(folders(&top.join("bin").join("victory.exe")), [top.join("bin").join(FOLDER), top.join(FOLDER)]);
        assert!(is_it(&top.join(FOLDER).join(DLL)));
        assert!(!is_it(&top.join("mods").join(DLL)));
    }
}
