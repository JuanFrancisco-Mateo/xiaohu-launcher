//! What the start needs of the PC and of the player's settings.
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::core::Interface;

/// Where Native's things lie, if nobody says otherwise: a folder of its own, never Classic's.
pub(crate) fn home() -> Option<PathBuf> {
    xiaohu_native_core::config::home()
}

/// The start of the names of the logs, and how many are kept. (A start writes up to two, and one more for each time the game starts itself again.)
const PREFIX: &str = "native-";
const KEEP: usize = 24;
/// `XIAOHU_NATIVE_LOGS_MB=<n>`: and no more of them than have so many MB together. (Nobody says so: as many as there are. A log grows by about 65 bytes a frame,
/// 14 MB in an hour at 60 fps, and has no end: 24 long evenings come to more than a gigabyte.)
const LOGS_MB: &str = "XIAOHU_NATIVE_LOGS_MB";
/// So many stay, however large: those of the last starts are what somebody asks for.
const STAY: usize = 4;

/// How many of the oldest logs go, of so many with these bytes (the oldest first).
fn too_many(bytes: &[u64], most: Option<u64>) -> usize {
    let mut goes = bytes.len().saturating_sub(KEEP - 2);
    if let Some(most) = most {
        while goes + STAY < bytes.len() && bytes[goes..].iter().sum::<u64>() > most {
            goes += 1;
        }
    }
    goes
}

/// The first part of the names of this start's logs, in a folder that is there. The oldest beyond [`KEEP`] go.
pub(crate) fn logs(home: &Path) -> Option<PathBuf> {
    let folder = home.join("logs");
    std::fs::create_dir_all(&folder).ok()?;
    let is_log = |name: &str| name.starts_with(PREFIX) && name.ends_with(".log");
    let mut old: Vec<_> = std::fs::read_dir(&folder).ok()?.flatten().filter(|e| e.file_name().to_str().is_some_and(is_log)).map(|e| e.path()).collect();
    old.sort_by_key(|path| std::fs::metadata(path).and_then(|m| m.modified()).ok());
    let most = std::env::var(LOGS_MB).ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|&mb| mb > 0).map(|mb| mb.saturating_mul(1_000_000));
    let bytes: Vec<u64> = old.iter().map(|path| std::fs::metadata(path).map_or(0, |m| m.len())).collect();
    for path in &old[..too_many(&bytes, most)] {
        let _ = std::fs::remove_file(path);
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    Some(folder.join(format!("{PREFIX}{now}-{}", std::process::id())))
}

/// The value of a row in a settings file (its last line), as written; where it says nothing, what the player has in Classic, as the game's program takes it.
pub(crate) fn setting(settings: &Path, key: &str) -> Option<String> {
    let own = std::fs::read(settings).ok().and_then(|text| value_in(&String::from_utf8_lossy(&text), key));
    let of_classic = || xiaohu_native_core::classic::carried().setting(key).map(str::to_owned);
    counts(own, of_classic)
}

/// `default` is as in Classic, and `own` as if nobody had said anything anywhere (`settings/mod.rs` of the engine).
fn counts(own: Option<String>, of_classic: impl Fn() -> Option<String>) -> Option<String> {
    match own {
        Some(own) if own.eq_ignore_ascii_case("own") => None,
        Some(own) if !own.eq_ignore_ascii_case("default") => Some(own),
        _ => of_classic(),
    }
}

fn value_in(text: &str, key: &str) -> Option<String> {
    let lines = text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|line| !line.starts_with(['#', ';', '[']));
    let of = lines.filter_map(|line| line.split_once('=')).filter(|(name, _)| name.trim() == key).last()?.1;
    // (A remark behind a value has a space before its sign.)
    let of = of.find(" ;").map_or(of, |at| &of[..at]).trim();
    (!of.is_empty() && !of.contains('\u{fffd}')).then(|| of.to_owned())
}

/// Whether a process of that very file runs, and not of another of its name.
pub(crate) fn runs_as_a_process(program: &Path) -> bool {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    let Ok(program) = program.canonicalize() else { return false };
    let is_it = |id: u32| {
        let mut name = [0u16; 1024];
        let mut long = name.len() as u32;
        // SAFETY: a process opened to ask its name, with room for as much as is said, and closed again.
        let said = unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
            if process.is_null() {
                return false;
            }
            let said = QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut long) != 0;
            CloseHandle(process);
            said
        };
        said && PathBuf::from(std::ffi::OsString::from_wide(&name[..long as usize])).canonicalize().is_ok_and(|file| file == program)
    };
    // SAFETY: a list of its own, closed below; the entry says its size as asked for.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if all == INVALID_HANDLE_VALUE {
            // (Unknown: taken for a game that runs, for two would write over each other's saves.)
            return true;
        }
        let mut one = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..std::mem::zeroed() };
        let mut found = false;
        let mut more = Process32FirstW(all, &mut one) != 0;
        while more && !found {
            found = one.th32ProcessID != std::process::id() && is_it(one.th32ProcessID);
            more = Process32NextW(all, &mut one) != 0;
        }
        CloseHandle(all);
        found
    }
}

/// Making the pack is work somebody waits for: Windows is not to slow it down as it does programs without a window.
pub(crate) fn keep_full_speed() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling,
        SetProcessInformation,
    };
    let keep = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED, StateMask: 0 };
    // SAFETY: plain settings for this process; `keep` outlives the call.
    unsafe { SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const keep).cast(), size_of_val(&keep) as u32) };
}

/// A PC nobody touches does not fall asleep over the many minutes of a first start. (The screen may go dark; the wish ends with this process.)
pub(crate) fn keep_awake() {
    use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
    // SAFETY: a plain wish of this thread's.
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
}

/// What of the PC's memory a program could still have without anything being put away for it, and without Windows refusing somebody
/// (`XIAOHU_NATIVE_PRETEND_RAM_MB`: as if the PC had only so much; the game's program heeds that too: `system/ram.rs`).
pub(crate) fn free_memory() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: a plain question with a structure that says how large it is.
    let said = unsafe {
        let mut all: MEMORYSTATUSEX = std::mem::zeroed();
        all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut all) != 0).then_some(all)
    }?;
    let most = std::env::var("XIAOHU_NATIVE_PRETEND_RAM_MB").ok().and_then(|mib| mib.trim().parse::<u64>().ok()).filter(|mib| *mib >= 2048);
    let less = most.map_or(0, |mib| said.ullTotalPhys.saturating_sub(mib << 20));
    Some(said.ullAvailPhys.min(said.ullAvailPageFile).saturating_sub(less))
}

/// The pack is made by no more threads than the PC has memory for (`XIAOHU_NATIVE_MEMORY_WORKERS=0`: by all that were asked for).
pub(crate) fn mind_memory() {
    const SWITCH: &str = "XIAOHU_NATIVE_MEMORY_WORKERS";
    if std::env::var_os(SWITCH).is_none() || xiaohu_native_core::switch::on(SWITCH) {
        xiaohu_native_pack::mind_memory(free_memory);
    }
}

/// Whether NVIDIA's driver gives the processor memory of this card that Windows does not offer: asked for (`XIAOHU_NATIVE_CVV`) and more than a card shows
/// with Resizable BAR off. The game's program takes the same answer (`render/cvv.rs`).
pub(crate) fn driver_gives_memory(device: &ID3D12Device) -> bool {
    use std::ffi::c_void;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    use windows_sys::core::w;
    /// Function numbers from NVIDIA's `nvapi_interface.h`.
    const INITIALIZE: u32 = 0x0150_E828;
    const QUERY_CPU_VISIBLE_VIDMEM: u32 = 0x2632_2BC3;
    /// What a card without Resizable BAR shows at the most.
    const USUAL: u64 = 256 << 20;
    if std::env::var("XIAOHU_NATIVE_CVV").as_deref() != Ok("1") {
        return false;
    }
    // SAFETY: Windows' own folder alone; the functions have the forms `nvapi.h` gives them, and what is not there is looked at first.
    unsafe {
        let library = LoadLibraryExW(w!("nvapi64.dll"), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if library.is_null() {
            return false;
        }
        let Some(find) = GetProcAddress(library, c"nvapi_QueryInterface".as_ptr().cast()) else { return false };
        let find = std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn(u32) -> *mut c_void>(find);
        let (begin, ask) = (find(INITIALIZE), find(QUERY_CPU_VISIBLE_VIDMEM));
        if begin.is_null() || ask.is_null() {
            return false;
        }
        let begin = std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> i32>(begin);
        let ask = std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut u64, *mut u64) -> i32>(ask);
        let (mut total, mut free) = (0, 0);
        begin() == 0 && ask(device.as_raw(), &raw mut total, &raw mut free) == 0 && total > USUAL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classics_value_counts_where_the_file_leaves_it_open() {
        let of = |own: Option<&str>| counts(own.map(str::to_owned), || Some("radeon".into()));
        assert_eq!([None, Some("default"), Some("own"), Some("Own"), Some("#1")].map(of), [Some("radeon"), Some("radeon"), None, None, Some("#1")].map(|v| v.map(str::to_owned)));
    }

    /// What the starter asks for a card: Classic's number stays behind, Native's own counts.
    #[test]
    fn only_natives_own_number_is_a_card() {
        let of = |own: Option<&str>, lines: &str| {
            let classic = xiaohu_native_core::classic::translate("", "", lines);
            counts(own.map(str::to_owned), || classic.setting("adapter").map(str::to_owned))
        };
        assert_eq!(of(None, "XIAOHU_ADAPTER=#2"), None);
        assert_eq!(of(Some("default"), "XIAOHU_ADAPTER=2"), None);
        assert_eq!(of(Some("#2"), "XIAOHU_ADAPTER=#1").as_deref(), Some("#2"));
        assert_eq!(of(None, "XIAOHU_ADAPTER=RTX 4060").as_deref(), Some("RTX 4060"));
    }

    #[test]
    fn a_row_is_read_as_the_menu_writes_it() {
        let text = "\u{feff}# nvapi_cvv = off\n[picture]\r\nnvapi_cvv = off\r\nnvapi_cvv = on ; mine\r\nrr_raw =\n";
        assert_eq!(value_in(text, "nvapi_cvv").as_deref(), Some("on"));
        assert_eq!((value_in(text, "rr_raw"), value_in(text, "picture")), (None, None));
    }

    #[test]
    fn the_oldest_logs_go_when_all_are_too_large() {
        // Nobody said how large: by their number alone.
        assert_eq!([0, 5, KEEP - 2, KEEP + 5].map(|n| too_many(&vec![1 << 40; n], None)), [0, 0, 0, 7]);
        assert_eq!(too_many(&[50, 40, 30, 20, 10, 5], Some(1000)), 0);
        assert_eq!(too_many(&[50, 40, 30, 20, 10, 5], Some(105)), 1);
        // The last ones stay, however large they are, and with few there is nothing to do.
        assert_eq!(too_many(&[50, 40, 30, 20, 10, 5], Some(1)), 2);
        assert_eq!((too_many(&[50, 40, 30], Some(1)), too_many(&[], Some(1))), (0, 0));
    }

    #[test]
    fn old_logs_go_and_others_stay() {
        let home = std::env::temp_dir().join(format!("xiaohu-native-start-logs-{}", std::process::id()));
        std::fs::create_dir_all(home.join("logs")).unwrap();
        for n in 0..KEEP + 5 {
            std::fs::write(home.join("logs").join(format!("{PREFIX}{n}.log")), "").unwrap();
        }
        std::fs::write(home.join("logs").join("crashes.log"), "").unwrap();
        let first = logs(&home).unwrap();
        assert!(first.file_name().unwrap().to_str().unwrap().starts_with(PREFIX));
        assert_eq!(std::fs::read_dir(home.join("logs")).unwrap().count(), KEEP - 2 + 1);
        std::fs::remove_dir_all(home).unwrap();
    }
}
