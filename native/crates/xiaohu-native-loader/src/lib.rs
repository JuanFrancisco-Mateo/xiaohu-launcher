//! Runs a title's original x86-64 code natively, inside our process.
//!
//! Xbox Series X|S executables are x86-64 PE32+ images built for a Zen 2
//! CPU, so the machine code needs no translation. What differs is the
//! platform underneath, so the loader's job is to:
//!
//! 1. [`prepare()`] a lightly patched copy of the image (pure): mark
//!    it as a DLL, remove its entry point and import directory, and detach
//!    its TLS callbacks, so the Windows loader maps it, relocates it,
//!    allocates its static TLS and registers its unwind tables, but runs
//!    none of its code and resolves none of its imports;
//! 2. load that copy as a real module (debuggers, profilers, crash dumps
//!    and stack walks all see it);
//! 3. map the DLLs the title ships beside it the same way
//!    (`load_title_dlls`);
//! 4. bind every import ourselves through an [`ImportResolver`], our
//!    runtime (`xiaohu-native-hle`), the host or the title's DLLs, and route
//!    anything unresolved to a generated stub that reports exactly what
//!    was called;
//! 5. initialise the title's DLLs, then run TLS callbacks and the entry
//!    point on a thread with the stack size the image asks for; from then
//!    on, pass every thread start and end on to the attached images.

pub mod callhook;
mod console_insn;
mod crash;
mod empty_draws;
mod parachute_guard;
mod entry_type;
mod frame_contexts;
mod frame_pools;
mod script_guard;
mod script_null;
mod detour;
pub mod vehicle_notch;
pub mod mod_cost;
mod hooks;
pub mod prepare;
mod after;
mod relocate;
mod replay;
pub mod resolve;
mod stacks;
mod stream_stop;
mod threads;
mod thunks;
mod title_faults;
mod tls;
#[cfg(feature = "diagnostics")]
mod tls_watch;
mod windows;

pub use crash::{
    at_once_in_a_crash, before_a_crash_ends_it, step_over_checks, locate, log_crash, last_report, loaded_mods, log_crashes_to, note_loaded_mods, note_title_output, report_crashes,
    report_unhandled, report_unhandled_crashes, take_back_the_reports, tell_about_memory,
};
pub use parachute_guard::enable_parachute_guard;
pub use empty_draws::leave_out_empty_draws;
pub use entry_type::answer_entries_without_a_type;
pub use frame_contexts::wait_for_contexts;
pub use frame_pools::wait_for_pools;
pub use script_guard::guard_scripts;
pub use script_null::answer_gone_objects;
pub use after::call_after;
pub use detour::{DetourError, call_site, call_stub, call_stub_sized, detour, jump_site, near_data, patch, replace, swap, take};
pub use prepare::{PrepareError, PreparedImage, prepare};
pub use relocate::{MoveError, Moved, function_ends, move_data};
pub use replay::{MAX_ADDED, detour_found, replay_bytes, replay_dirty, replay_for, replay_install, replayed};
pub use hooks::watchdog_heartbeat;
pub use resolve::{ImportResolver, Provenance, Resolution};
pub use stream_stop::go_on_with_a_full_pool;
pub use stacks::{Thread, dump_stacks, dump_stacks_on_schedule};
pub use threads::disable_thread_calls;
pub use thunks::UnimplementedPolicy;
pub use title_faults::{CLOCK, LEFT_ALONE, by_its_own_switch, enable_title_faults, title_fault_notices};
pub use tls::title_tls_index;
#[cfg(feature = "diagnostics")]
pub use tls_watch::{TlsWatchCounts, tls_watch_counts};
pub use windows::{
    BindReport, LoadedImage, MissingImport, SlotError, WithTitleDlls, load, load_title_dll,
    load_title_dlls, own_module, own_program,
};

/// `DLL_PROCESS_ATTACH`, for TLS callbacks.
pub const DLL_PROCESS_ATTACH: u32 = 1;
/// `DLL_PROCESS_DETACH`.
pub const DLL_PROCESS_DETACH: u32 = 0;
