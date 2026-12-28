//! Where NVIDIA's files for DLSS are looked for, which the player has: this program brings none.
//!
//! In this order: the folder `XIAOHU_NATIVE_DLSS_PATH` names, which the launcher sets to the one its `Get-NVIDIA-DLSS.cmd` fills; `dlss` beside the program
//! and beside `xiaohu-native.exe`, which is one folder above it; beside either; and what `Get-NVIDIA-DLSS.cmd` has fetched ([`fetched`]), for a start
//! without the launcher. NGX gets the folders in the order they are to count.
//!
//! The library for neural rendering goes about in two kinds with one name: NVIDIA's own, and one that is not signed, which NGX refuses. So a folder with
//! one that is not signed goes behind the others where one of those has a signed one.
use std::path::{Path, PathBuf};

pub(super) const NEURAL: &str = "nvngx_dlssnr.dll";
/// DLSS' own.
pub(super) const UPSCALER: &str = "nvngx_dlss.dll";
/// Ray Reconstruction's.
pub(super) const RAYS: &str = "nvngx_dlssd.dll";

/// The folder `xiaohu-native.exe` is in: the one above this program's, if that is called `native`; else this program stands where it would.
pub(super) fn starts_folder() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    above(exe.parent()?).map(Path::to_owned)
}

fn above(program: &Path) -> Option<&Path> {
    if program.file_name().is_some_and(|name| name.eq_ignore_ascii_case("native")) { program.parent() } else { Some(program) }
}

/// Where `Get-NVIDIA-DLSS.cmd` puts them, in the folder it lies in.
const FETCHED: &str = r"nvidia-sdk\Streamline\bin\x64";

/// Where they may lie once fetched: in the folder of the package, which has `xiaohu-native.exe` (in the folder `start`) in its `target\native`, or beside
/// that where it was taken out alone; and in the folder of both engines (`shared`), where Classic looks as well.
fn fetched(start: Option<&Path>, shared: Option<&Path>) -> Vec<PathBuf> {
    let is = |folder: &Path, name: &str| folder.file_name().is_some_and(|its| its.eq_ignore_ascii_case(name));
    let package = start.filter(|s| is(s, "native")).and_then(Path::parent).filter(|s| is(s, "target")).and_then(Path::parent);
    package.into_iter().chain(start).chain(shared).map(|folder| folder.join(FETCHED)).filter(|f| f.join(UPSCALER).is_file()).collect()
}

/// The folders there are, in the order they count.
pub(super) fn folders() -> Vec<PathBuf> {
    let of = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let program = std::env::current_exe().ok().and_then(|exe| exe.parent().map(PathBuf::from));
    let programs: Vec<_> = program.into_iter().chain(starts_folder()).collect();
    let mut all = there(of("XIAOHU_NATIVE_DLSS_PATH"), &programs);
    let shared = xiaohu_native_core::config::usual_home();
    for folder in fetched(starts_folder().as_deref(), shared.as_deref().and_then(Path::parent)) {
        if !all.contains(&folder) {
            all.push(folder);
        }
    }
    in_order(all, signed)
}

/// `programs`: this program's folder and that of `xiaohu-native.exe`, which may be the same.
fn there(named: Option<PathBuf>, programs: &[PathBuf]) -> Vec<PathBuf> {
    let has = |folder: &PathBuf, file: &str| folder.join(file).is_file();
    let dlss = programs.iter().map(|p| p.join("dlss"));
    let beside = programs.iter().filter(|p| has(p, NEURAL) || has(p, UPSCALER)).cloned();
    let mut all: Vec<PathBuf> = Vec::new();
    for folder in named.into_iter().chain(dlss).chain(beside).filter(|f| f.is_dir()) {
        if !all.contains(&folder) {
            all.push(folder);
        }
    }
    all
}

/// Those with a library for neural rendering that is not signed go last, if there is a signed one. (To look takes a while, so only where there is a choice.)
fn in_order(all: Vec<PathBuf>, signed: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let with: Vec<_> = all.iter().map(|f| f.join(NEURAL)).filter(|f| f.is_file()).collect();
    if with.len() < 2 || signed(&with[0]) {
        return all;
    }
    let not: Vec<_> = with.iter().filter(|f| !signed(f)).filter_map(|f| f.parent()).collect();
    if not.len() == with.len() {
        return all;
    }
    let (last, first): (Vec<_>, Vec<_>) = all.iter().cloned().partition(|f| not.contains(&f.as_path()));
    first.into_iter().chain(last).collect()
}

/// Whether Windows finds the file signed by somebody it trusts, and unchanged since.
pub(super) fn signed(file: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::WinTrust::*;
    let path: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        hFile: std::ptr::null_mut(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: filled descriptions that live through both calls; the second gives back what the first one opened.
    unsafe {
        let said = WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast());
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast());
        said == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(folder: &Path, files: &[&str]) {
        std::fs::create_dir_all(folder).unwrap();
        files.iter().for_each(|f| std::fs::write(folder.join(f), b"x").unwrap());
    }

    #[test]
    fn the_players_folders_count_and_a_signed_library_goes_first() {
        let root = std::env::temp_dir().join(format!("xiaohu-native-nvidia-{}", std::process::id()));
        let (program, named) = (root.join("program"), root.join("named"));
        let dlss = program.join("dlss");
        let all = || there(Some(named.clone()), std::slice::from_ref(&program));
        put(&program, &[]);
        assert!(all().is_empty());
        put(&dlss, &["nvngx_dlss.dll", NEURAL]);
        assert_eq!(all(), [dlss.clone()]);
        put(&program, &[NEURAL]);
        assert_eq!(all(), [dlss.clone(), program.clone()]);
        put(&named, &["nvngx_dlss.dll"]);
        assert_eq!(all(), [named.clone(), dlss.clone(), program.clone()]);
        // The one in the folder dlss is not signed, the one beside the program is.
        assert_eq!(in_order(all(), |f| f.parent() == Some(&*program)), [named.clone(), program.clone(), dlss.clone()]);
        assert_eq!(in_order(all(), |_| false), all());
        assert_eq!(in_order(all(), |_| true), all());
        assert!(!signed(&program.join(NEURAL)));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_was_fetched_is_found_without_the_launcher() {
        let root = std::env::temp_dir().join(format!("xiaohu-native-nvidia-fetched-{}", std::process::id()));
        let (package, shared) = (root.join("package"), root.join("victory"));
        let start = package.join(r"target\native");
        let all = || fetched(Some(&start), Some(&shared));
        put(&start, &[]);
        put(&package.join(FETCHED), &["sl.interposer.dll"]);
        assert!(all().is_empty(), "without DLSS's own library it is not whole");
        put(&package.join(FETCHED), &[UPSCALER]);
        put(&shared.join(FETCHED), &[UPSCALER]);
        assert_eq!(all(), [package.join(FETCHED), shared.join(FETCHED)]);
        // Somewhere else than in a package nothing above its folder is looked at.
        let alone = package.join(r"other\native");
        assert!(fetched(Some(&alone), None).is_empty());
        put(&alone.join(FETCHED), &[UPSCALER]);
        assert_eq!(fetched(Some(&alone), None), [alone.join(FETCHED)]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_lies_beside_the_start_counts_for_the_program_in_the_folder_below() {
        let root = std::env::temp_dir().join(format!("xiaohu-native-nvidia-above-{}", std::process::id()));
        let (start, named) = (root.join("start"), root.join("named"));
        let programs = [start.join("native"), start.clone()];
        assert_eq!((above(&programs[0]), above(&start)), (Some(&*start), Some(&*start)));
        put(&programs[0], &[]);
        put(&named, &["nvngx_dlss.dll"]);
        put(&start, &["nvngx_dlss.dll"]);
        put(&start.join("dlss"), &["nvngx_dlss.dll"]);
        assert_eq!(there(Some(named.clone()), &programs), [named, start.join("dlss"), start.clone()]);
        // One folder for both counts once.
        assert_eq!(there(None, &[start.clone(), start.clone()]), [start.join("dlss"), start]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
