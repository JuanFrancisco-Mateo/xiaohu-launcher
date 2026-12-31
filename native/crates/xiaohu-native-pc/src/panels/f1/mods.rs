//! The page Mods (`crate::mods`, docs/MODS.md): the switches for plain mods and for VISE, what is installed, and a list of what can be done with one,
//! shown like the menu's other lists. The first of the two switches that goes on asks first.
//!
//! While both are off, no folder is looked at. By Neo664evr (pull request 16), joined here with our own work.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::State;
use super::menu::{self, BACK, CONFIRM, DOWN, UP};
use super::share::{self, Wants};
use super::tools::{self, ListView};
use crate::mods::{self as backend, Entry, Kept, Kind, PackProgress, Switch, Why};
use crate::panels::f1::base::gpu::overlay::dmenu;

fn t(key: &str) -> &str {
    crate::panels::f1::base::core::i18n::text(key)
}

fn f(key: &str, args: &[&dyn std::fmt::Display]) -> String {
    crate::panels::f1::base::core::i18n::format(key, args)
}

fn say(s: &mut State, note: impl Into<String>) {
    s.menu.note = Some(note.into());
}

fn failed(why: &Why) -> String {
    f("look.mods.failed", &[&why.said()])
}

// ---------------------------------------------------------------- the switches

/// One of the two switches.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Which {
    Plain,
    Vise,
}

impl Which {
    /// What the menu's own file has for a switch that is off. (VISE's keeps the word: the start asks nobody who has said no.)
    fn off(self) -> Option<&'static str> {
        (self == Which::Vise).then_some("0")
    }

    /// The line of the menu's own file.
    fn row(self) -> &'static str {
        match self {
            Which::Plain => backend::PLAIN_ROW,
            Which::Vise => backend::VISE_ROW,
        }
    }

    pub(super) fn label(self) -> &'static str {
        t(match self {
            Which::Plain => "look.mods.plain.label",
            Which::Vise => "look.mods.vise.label",
        })
    }

    pub(super) fn about(self) -> &'static str {
        t(match self {
            Which::Plain => "look.mods.plain.about",
            Which::Vise => "look.mods.vise.about",
        })
    }
}

fn kept(s: &State) -> Kept {
    // (Asked several times for every line of every painting: what is there is looked at, not copied.)
    s.menu.values.as_ref().map_or_else(|| super::mods_of(&menu::values(s)), super::mods_of)
}

pub(super) fn switch(s: &State, which: Which) -> Switch {
    match which {
        Which::Plain => backend::plain_switch(kept(s)),
        Which::Vise => backend::vise_switch(kept(s)),
    }
}

pub(super) fn any_on(s: &State) -> bool {
    switch(s, Which::Plain).on || switch(s, Which::Vise).on
}

/// Whether the switch stands otherwise than when the game began.
pub(super) fn waits(s: &State, which: Which) -> bool {
    let began = backend::began();
    switch(s, which).on != if which == Which::Plain { began.plain } else { began.vise }
}

/// What stands under the switch's description.
pub(super) fn notes(s: &State, which: Which) -> Vec<String> {
    let mut notes = vec![t("look.console.next").to_owned()];
    if let Some(by) = switch(s, which).fixed {
        notes.push(f("look.start.fixed_by", &[&by]));
    }
    if which == Which::Vise && backend::began().vise && !backend::vise_runs() {
        notes.insert(0, t("look.mods.vise.not_loaded").to_owned());
    }
    if which == Which::Vise && backend::vise_runs() {
        match crate::vise::textures_are() {
            // (Where Native has brought them itself, nobody misses the plugin.)
            crate::vise::Textures::Old if !crate::system::mod_textures::come() => notes.insert(0, t("look.mods.vise.textures_old").to_owned()),
            crate::vise::Textures::Come if crate::system::textures_are_a_mods() => notes.insert(0, t("look.mods.vise.textures").to_owned()),
            _ => {}
        }
    }
    if let Some(yes) = backend::before().filter(|_| which == Which::Vise) {
        notes.insert(0, t(if yes { "look.mods.vise.before_yes" } else { "look.mods.vise.before_no" }).to_owned());
    }
    if let Some(module) = crate::render::present_hook::module_name() {
        notes.insert(0, f("look.mods.present_hook", &[&module]));
    }
    // (Until runs have shown that the two go together: it is said before the game is started with both.)
    if which == Which::Vise && kziox_is_there(s) {
        notes.insert(0, t("look.mods.vise.kziox").to_owned());
    }
    notes
}

/// Whether the AI filter of KZIOX REAL lies among VISE's plugins and VISE is on. (Looked for once a second at the most: this is asked for every painting.)
fn kziox_is_there(s: &State) -> bool {
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    if !switch(s, Which::Vise).on {
        return false;
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    match *last {
        Some((at, is)) if at.elapsed() < AGAIN => is,
        _ => {
            let is = crate::vise::folder().is_ok_and(|folder| crate::vise::is_a_file(&folder.join("plugins").join("kz-neural.asi")));
            *last = Some((Instant::now(), is));
            is
        }
    }
}

/// The switch is wanted `on` or not. While neither is on, a yes is asked for first.
pub(super) fn set(s: &mut State, which: Which, on: bool) {
    let now = switch(s, which);
    if let Some(by) = now.fixed {
        say(s, f("look.start.fixed_by", &[&by]));
        return;
    }
    if now.on == on {
        return;
    }
    if on && kept(s) == Kept::default() {
        tools::open_mods(Page::Ask { which, at: Page::NO });
        // The question must be painted before another click.
        dmenu::forget();
        return;
    }
    put(s, which, on);
}

/// Whether VISE itself lies in its folder (a regular file, never a link).
fn vise_is_there() -> bool {
    crate::vise::folder().is_ok_and(|folder| crate::vise::is_a_file(&folder.join(crate::vise::CORE)))
}

fn put(s: &mut State, which: Which, on: bool) {
    let note = match which {
        _ if !on => "look.mods.off_note",
        Which::Vise if !vise_is_there() => "look.mods.vise.missing",
        _ => "look.mods.on_note",
    };
    say(s, t(note));
    tracing::info!("settings       menu: {} -> {}", which.row(), if on { "on" } else { "off" });
    // (Where the file cannot be written now, that is what the menu says.)
    menu::set_value(s, which.row(), if on { Some("1") } else { which.off() });
    if on {
        crate::render::present_hook::on_mod_changed();
    }
    look_again();
}

/// RESET ALL: mods are off by themselves.
pub(super) fn reset(s: &mut State) {
    for which in [Which::Plain, Which::Vise] {
        if menu::values(s).contains_key(which.row()) {
            menu::set_value(s, which.row(), which.off());
        }
    }
    look_again();
}

// ---------------------------------------------------------------- what is installed

/// The folders are read again after this, while the menu shows.
const AGAIN: Duration = Duration::from_secs(1);
static SEEN: Mutex<Option<(Instant, Vec<Entry>)>> = Mutex::new(None);

fn seen() -> MutexGuard<'static, Option<(Instant, Vec<Entry>)>> {
    SEEN.lock().unwrap_or_else(|e| e.into_inner())
}

fn look_again() {
    *seen() = None;
}

/// What is installed for the switches that are on: packs, then plain mods, VISE plugins, and VISE scripts.
pub(super) fn entries(s: &State) -> Vec<Entry> {
    let [plain, vise] = [Which::Plain, Which::Vise].map(|which| switch(s, which).on);
    if !plain && !vise {
        return Vec::new();
    }
    let mut seen = seen();
    if let Some((at, all)) = &*seen
        && at.elapsed() < AGAIN
    {
        return all.clone();
    }
    let plain_dir = plain.then(backend::folder).flatten();
    let vise_dir = vise.then(|| crate::vise::folder().ok()).flatten();
    let all = backend::list_all(plain_dir.as_deref(), vise_dir.as_deref());
    *seen = Some((Instant::now(), all.clone()));
    all
}

/// What stands in the row for textures of mods: how many of the game's are replaced, and how many files do not fit. Nothing: there are none, and no row.
pub(super) fn textures() -> Option<String> {
    crate::system::mod_textures::found().map(|found| f("look.mods.textures.value", &[&found.replaced, &found.not]))
}

fn find(s: &State, id: &str, kind: Kind) -> Option<Entry> {
    entries(s).into_iter().find(|entry| entry.kind == kind && entry.id == id)
}

pub(super) fn name(entry: &Entry) -> String {
    let name = backend::shown(&entry.id);
    match entry.kind {
        Kind::Plain | Kind::Pack => name,
        Kind::Plugin | Kind::Script => format!("{name} (VISE)"),
    }
}

pub(super) fn state(entry: &Entry) -> &'static str {
    t(match (entry.loaded, entry.on) {
        (true, true) => "look.mods.state.loaded",
        (true, false) => "look.mods.state.loaded_off",
        (false, true) => "look.mods.state.on",
        (false, false) => "look.mods.state.off",
    })
}

pub(super) fn about(entry: &Entry) -> &'static str {
    t(match entry.kind {
        _ if entry.is_vises_own() => "look.mods.vises_own.about",
        Kind::Plain => "look.mods.file.about",
        Kind::Plugin => "look.mods.plugin.about",
        Kind::Script => "look.mods.script.about",
        Kind::Pack => "look.mods.pack.about",
    })
}

// ---------------------------------------------------------------- a list in place of the rows

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Load,
    On,
    Off,
    Remove,
    Back,
}

fn actions(entry: Option<&Entry>) -> Vec<Action> {
    let mut all = Vec::new();
    if let Some(entry) = entry {
        if entry.kind == Kind::Plain && entry.on && !entry.loaded {
            all.push(Action::Load);
        }
        all.push(if entry.on { Action::Off } else { Action::On });
        if !entry.is_vises_own() {
            all.push(Action::Remove);
        }
    }
    all.push(Action::Back);
    all
}

pub(super) enum Page {
    /// Before the first switch goes on: No, picked at first, and Yes.
    Ask { which: Which, at: usize },
    /// What can be done with one mod. Remove wants a second press.
    One { id: String, kind: Kind, at: usize, armed: bool },
}

impl Page {
    const NO: usize = 0;
    const YES: usize = 1;
}

/// The list for the mod of row `at`.
pub(super) fn open(s: &mut State, at: usize) {
    let Some(entry) = entries(s).into_iter().nth(at) else {
        say(s, failed(&Why::Gone));
        return;
    };
    tools::open_mods(Page::One { id: entry.id, kind: entry.kind, at: 0, armed: false });
    dmenu::forget();
}

/// The pointer is on line `row` ([`tools::list_point`]).
pub(super) fn point(page: &mut Page, row: usize) -> Option<bool> {
    // (The most lines a mod's list can have; one behind the last is taken for the last where a key is pressed.)
    const MOST: usize = 4;
    let (at, lines) = match page {
        Page::Ask { at, .. } => (at, 2),
        Page::One { at, armed, .. } => {
            if *at != row {
                *armed = false;
            }
            (at, MOST)
        }
    };
    (row < lines).then(|| std::mem::replace(at, row) != row)
}

pub(super) fn view(s: &State, page: &Page) -> ListView {
    let line = |key: &str| (t(key).to_owned(), String::new());
    match page {
        Page::Ask { at, .. } => ListView {
            title: t("look.mods.ask.title").to_owned(),
            rows: vec![line("look.mods.ask.no"), line("look.mods.ask.yes")],
            picked: *at,
            about_title: t("look.mods.ask.title").to_owned(),
            about: t("look.mods.ask.about").to_owned(),
        },
        Page::One { id, kind, at, .. } => {
            let entry = find(s, id, *kind);
            let rows: Vec<_> = actions(entry.as_ref())
                .into_iter()
                .map(|action| {
                    line(match action {
                        Action::Load => "look.mods.load",
                        Action::On => "look.mods.switch_on",
                        Action::Off => "look.mods.switch_off",
                        Action::Remove => "look.mods.remove",
                        Action::Back => "look.list.back",
                    })
                })
                .collect();
            let title = entry.as_ref().map_or_else(|| backend::shown(id), name);
            ListView {
                title: title.clone(),
                picked: (*at).min(rows.len() - 1),
                rows,
                about_title: title,
                about: entry.as_ref().map_or_else(|| failed(&Why::Gone), |entry| format!("{} {}", about(entry), t("look.mods.list.about"))),
            }
        }
    }
}

/// A key pressed on such a list. False: it closes.
pub(super) fn act(s: &mut State, page: &mut Page, act: u32) -> bool {
    if act & BACK != 0 {
        return false;
    }
    let step = |at: usize, n: usize| if act & UP != 0 { (at + n - 1) % n } else { (at + 1) % n };
    match page {
        Page::Ask { at, .. } if act & (UP | DOWN) != 0 => *at = step(*at, 2),
        Page::Ask { which, at } if act & CONFIRM != 0 => {
            if *at == Page::YES {
                put(s, *which, true);
            }
            return false;
        }
        Page::Ask { .. } => {}
        Page::One { id, kind, at, armed } => {
            let entry = find(s, id, *kind);
            let actions = actions(entry.as_ref());
            *at = (*at).min(actions.len() - 1);
            if act & (UP | DOWN) != 0 {
                *at = step(*at, actions.len());
                *armed = false;
            } else if act & CONFIRM != 0 {
                let was_armed = std::mem::take(armed);
                let Some(entry) = entry else { return false };
                match actions[*at] {
                    Action::Back => return false,
                    Action::Remove if !was_armed => {
                        *armed = true;
                        say(s, f("look.mods.remove.again", &[&name(&entry)]));
                    }
                    Action::Load => load(s, entry),
                    action => {
                        if job_running() {
                            say(s, t("look.mods.job.busy"));
                            return true;
                        }
                        if entry.kind == Kind::Pack {
                            let label = name(&entry);
                            let kind = match action {
                                Action::Remove => JobKind::Remove,
                                Action::On => JobKind::SwitchOn,
                                _ => JobKind::SwitchOff,
                            };
                            let date = crate::player::save_share::stamp()[..10].to_owned();
                            let note = start_pack_job(kind, label.clone(), move |progress| {
                                let done = match action {
                                    Action::Remove => backend::remove_with_progress(&entry, &date, Some(&progress))
                                        .map(|to| f("look.mods.removed", &[&label, &to])),
                                    _ => backend::set_on_with_progress(&entry, action == Action::On, Some(&progress))
                                        .map(|()| t(if action == Action::On { "look.mods.on_note" } else { "look.mods.off_note" }).to_owned()),
                                };
                                let changed = action == Action::On && done.is_ok();
                                (done.unwrap_or_else(|why| failed(&why)), changed)
                            });
                            say(s, note);
                            return false;
                        }
                        let done = match action {
                            Action::Remove => backend::remove(&entry, &crate::player::save_share::stamp()[..10]).map(|to| f("look.mods.removed", &[&name(&entry), &to])),
                            _ => backend::set_on(&entry, action == Action::On).map(|()| t(if action == Action::On { "look.mods.on_note" } else { "look.mods.off_note" }).to_owned()),
                        };
                        if action == Action::On && done.is_ok() {
                            crate::render::present_hook::on_mod_changed();
                        }
                        look_again();
                        let closes = done.is_ok() && action == Action::Remove;
                        say(s, done.unwrap_or_else(|why| failed(&why)));
                        return !closes;
                    }
                }
            }
        }
    }
    true
}

/// Loads a mod into the running game. On a thread of its own, with no lock of the menu's held: what a mod does first may take as long as it likes.
fn load(s: &mut State, entry: Entry) {
    say(s, f("look.mods.loading", &[&name(&entry)]));
    let begun = std::thread::Builder::new().name("xiaohu-native-mod".into()).spawn(move || {
        let done = std::panic::catch_unwind(|| backend::load(&entry));
        let note = match done {
            Ok(Ok(())) => {
                tracing::info!("mods: {} loaded while the game runs", backend::shown(&entry.id));
                crate::render::present_hook::on_mod_changed();
                xiaohu_native_loader::mod_cost::say();
                f("look.mods.load.done", &[&name(&entry)])
            }
            Ok(Err(why)) => {
                tracing::warn!("mods: {} did not load while the game runs: {}", backend::shown(&entry.id), crate::panels::f1::base::core::i18n::in_english(|| why.said()));
                failed(&why)
            }
            Err(_) => failed(&Why::Windows(std::io::Error::other("it broke off (the log says more)"))),
        };
        look_again();
        if let Some(s) = super::state().as_mut()
            && super::menu_open()
        {
            say(s, note);
            super::look::show(s);
        }
    });
    if let Err(why) = begun {
        say(s, failed(&Why::Windows(why)));
    }
}

// ---------------------------------------------------------------- background pack jobs (one at a time)

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum JobKind {
    Add,
    SwitchOn,
    SwitchOff,
    Remove,
}

struct ActiveJob {
    kind: JobKind,
    name: String,
    progress: Arc<PackProgress>,
    last_shown: (usize, usize),
    last_paint: Instant,
    finished: Option<(String, bool)>,
}

/// Fast-path atomic so `tick()` costs one relaxed load when no background pack job is running.
static JOB_ACTIVE: AtomicBool = AtomicBool::new(false);
static JOB: Mutex<Option<ActiveJob>> = Mutex::new(None);

fn job_running() -> bool {
    JOB_ACTIVE.load(Ordering::Acquire)
}

fn job_note(kind: JobKind, name: &str, done: usize, total: usize) -> String {
    if total == 0 {
        return f("look.mods.job.checking", &[&name]);
    }
    let key = match kind {
        JobKind::Add => "look.mods.job.adding",
        JobKind::SwitchOn => "look.mods.job.enabling",
        JobKind::SwitchOff => "look.mods.job.disabling",
        JobKind::Remove => "look.mods.job.removing",
    };
    f(key, &[&name, &done, &total])
}

struct InFlightGuard;

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        backend::set_pack_job_in_flight(false);
    }
}

fn start_pack_job(
    kind: JobKind,
    name: String,
    work: impl FnOnce(Arc<PackProgress>) -> (String, bool) + Send + 'static,
) -> String {
    let progress = Arc::new(PackProgress::new());
    {
        let mut slot = JOB.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return t("look.mods.job.busy").to_owned();
        }
        *slot = Some(ActiveJob {
            kind,
            name: name.clone(),
            progress: Arc::clone(&progress),
            last_shown: (0, 0),
            last_paint: Instant::now(),
            finished: None,
        });
        JOB_ACTIVE.store(true, Ordering::Release);
        backend::set_pack_job_in_flight(true);
    }
    let initial = job_note(kind, &name, 0, 0);
    let spawned = std::thread::Builder::new().name("xiaohu-native-pack".into()).spawn(move || {
        let _guard = InFlightGuard;
        let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(progress))) {
            Ok(res) => res,
            Err(_) => (failed(&Why::Cancelled), false),
        };
        let mut slot = JOB.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = slot.as_mut() {
            job.finished = Some(outcome);
        }
    });
    if let Err(why) = spawned {
        let mut slot = JOB.lock().unwrap_or_else(|e| e.into_inner());
        *slot = None;
        JOB_ACTIVE.store(false, Ordering::Release);
        backend::set_pack_job_in_flight(false);
        return failed(&Why::Windows(why));
    }
    initial
}

/// Polled from the F1 menu loop: updates live progress for a running background pack job and
/// surfaces its completion note or any cleaned-up unfinished pack from an earlier crash.
pub(super) fn tick(s: &mut State) {
    if s.menu.open
        && !job_running()
        && any_on(s)
        && let Some(cleaned) = backend::take_cleaned_pack_note()
    {
        say(s, f("look.mods.pack.cleaned", &[&cleaned]));
        super::look::show(s);
    }
    if !JOB_ACTIVE.load(Ordering::Acquire) {
        return;
    }
    let mut progress_note: Option<String> = None;
    let mut done_event: Option<(String, bool)> = None;
    {
        let mut slot = JOB.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = slot.as_mut() {
            if let Some(finished) = job.finished.take() {
                done_event = Some(finished);
                *slot = None;
                JOB_ACTIVE.store(false, Ordering::Release);
            } else {
                let snap = job.progress.snapshot();
                let due = snap != job.last_shown
                    && (job.last_paint.elapsed() >= Duration::from_millis(100) || (snap.1 > 0 && snap.0 >= snap.1));
                if due {
                    job.last_shown = snap;
                    job.last_paint = Instant::now();
                    progress_note = Some(job_note(job.kind, &job.name, snap.0, snap.1));
                }
            }
        } else {
            JOB_ACTIVE.store(false, Ordering::Release);
        }
    }
    if let Some((note, mod_changed)) = done_event {
        if mod_changed {
            crate::render::present_hook::on_mod_changed();
        }
        look_again();
        say(s, note);
        if s.menu.open {
            super::look::show(s);
        }
    } else if let Some(note) = progress_note {
        say(s, note);
        if s.menu.open {
            super::look::show(s);
        }
    }
}

// ---------------------------------------------------------------- adding, and the folder

/// ADD MOD: Windows' own dialog for `.zip`, `.dll`, `.asi`, or `.luau`, on a thread of its own (`super::share`).
pub(super) fn start_add(s: &mut State) {
    if job_running() {
        say(s, t("look.mods.job.busy"));
        return;
    }
    let begun = share::start_picker(None, Wants::Mod);
    say(s, t(if begun { "look.mods.add.choose" } else { "share.dialog_busy" }));
}

/// ADD MOD FOLDER: Windows' own folder picker for an unpacked mod folder (`super::share`).
pub(super) fn start_add_folder(s: &mut State) {
    if job_running() {
        say(s, t("look.mods.job.busy"));
        return;
    }
    let begun = share::start_picker(None, Wants::ModFolder);
    say(s, t(if begun { "look.mods.add_folder.choose" } else { "share.dialog_busy" }));
}

/// What the dialog gave: starts adding on a background thread so large packs never freeze the game.
pub(super) fn finish_pick(s: &State, result: Result<Option<PathBuf>, String>) -> String {
    let source = match result {
        Ok(Some(source)) => source,
        Ok(None) => return t("look.mods.add.cancelled").to_owned(),
        Err(why) => return f("share.dialog_failed", &[&why]),
    };
    if job_running() {
        return t("look.mods.job.busy").to_owned();
    }
    let of = |which, folder: fn() -> Option<PathBuf>| folder().filter(|_| switch(s, which).on);
    let plain = of(Which::Plain, backend::folder);
    let plugins = of(Which::Vise, backend::plugins);
    let scripts = of(Which::Vise, backend::scripts);
    let label = source
        .file_name()
        .and_then(|n| n.to_str())
        .map(backend::shown)
        .unwrap_or_else(|| "mod".to_owned());
    start_pack_job(JobKind::Add, label, move |progress| {
        let added = backend::add_with_progress(
            &source,
            plain.as_deref(),
            plugins.as_deref(),
            scripts.as_deref(),
            Some(&progress),
        );
        let note = match added {
            Ok(added) => {
                let shown_name = backend::shown(&added.name);
                let mut note = if added.needs_vise && !vise_is_there() {
                    f("look.mods.add.vise_missing", &[&shown_name])
                } else if added.kept {
                    f("look.mods.add.kept", &[&shown_name])
                } else {
                    f("look.mods.add.done", &[&shown_name])
                };
                if !added.others.is_empty() {
                    note.push(' ');
                    note.push_str(&f("look.mods.add.others", &[&some_of(&added.others)]));
                }
                if added.skipped_batch > 0 {
                    note.push(' ');
                    note.push_str(&f("look.mods.add.batch_note", &[&added.skipped_batch]));
                }
                note
            }
            Err(why) => failed(&why),
        };
        (note, false)
    })
}

/// The first few names, and how many more there are. (The log has all.)
fn some_of(names: &[String]) -> String {
    const MOST: usize = 3;
    let mut all: Vec<String> = names.iter().take(MOST).map(|name| backend::shown(name)).collect();
    if names.len() > MOST {
        all.push(format!("+{}", names.len() - MOST));
    }
    all.join(", ")
}

/// OPEN MODS FOLDER: that of the plain mods, else that of VISE's plugins.
pub(super) fn open_folder(s: &mut State) {
    let folder = if switch(s, Which::Plain).on { backend::folder() } else { backend::plugins() };
    let Some(folder) = folder else {
        say(s, failed(&Why::Gone));
        return;
    };
    let opened = std::fs::create_dir_all(&folder).and_then(|()| std::process::Command::new(explorer()).arg(&folder).spawn());
    if let Err(why) = opened {
        say(s, failed(&Why::Windows(why)));
    }
}

/// Windows' own File Explorer, by its whole path: by its name alone one beside the program would go first.
fn explorer() -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;
    let mut path = [0u16; 260];
    // SAFETY: room for as many letters as are said.
    let n = unsafe { GetWindowsDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    PathBuf::from(std::ffi::OsString::from_wide(path.get(..n).unwrap_or_default())).join("explorer.exe")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, kind: Kind, on: bool, loaded: bool) -> Entry {
        Entry { id: id.into(), path: id.into(), kind, on, loaded }
    }

    #[test]
    fn nothing_loaded_can_be_taken_out_and_plugins_wait_for_a_start() {
        use Action::*;
        let of = |id, kind, on, loaded| actions(Some(&entry(id, kind, on, loaded)));
        assert_eq!(of("a.dll", Kind::Plain, true, false), [Load, Off, Remove, Back]);
        assert_eq!(of("a.dll", Kind::Plain, true, true), [Off, Remove, Back]);
        assert_eq!(of("a.dll", Kind::Plain, false, false), [On, Remove, Back]);
        assert_eq!(of("a.asi", Kind::Plugin, true, false), [Off, Remove, Back]);
        assert_eq!(of("demo.luau", Kind::Script, true, false), [Off, Remove, Back]);
        assert_eq!(of("SamplePack", Kind::Pack, true, false), [Off, Remove, Back]);
        assert_eq!(of("SamplePack", Kind::Pack, false, false), [On, Remove, Back]);
        assert_eq!(of("vise-menu.asi", Kind::Plugin, true, true), [Off, Back]);
        assert_eq!(actions(None), [Back]);
        assert!(explorer().is_file());
    }

    /// Settings that somebody shares switch nothing on.
    #[test]
    fn imported_settings_switch_no_mods_on() {
        let file = format!("[xiaohu-native-settings]\nversion = 1\n[menu]\n{} = 1\n{} = 1\n[settings]\nmods = on\n", backend::PLAIN_ROW, backend::VISE_ROW);
        let plan = share::plan(&share::parse(&file).unwrap());
        assert_eq!((plan.count(), plan.ignored.len()), (0, 3), "{:?}", plan.ignored);
        assert!(super::super::extra::STARTS.iter().all(|row| ![backend::PLAIN_ROW, backend::VISE_ROW].contains(&row.key)));
    }

    #[test]
    fn only_a_one_in_the_menus_file_is_a_yes() {
        let of = |text| super::super::mods_of(&super::super::pairs(text));
        assert_eq!(of(""), Kept::default());
        assert_eq!(of("mods = 0\nvise = yes\n"), Kept::default());
        assert_eq!(of("mods = 1\n"), Kept { plain: true, vise: false });
        assert_eq!(of("vise = 1\n"), Kept { plain: false, vise: true });
        assert_eq!(of("vise = 0\n"), Kept::default());
    }

    #[test]
    fn a_long_list_of_names_is_cut_short() {
        let of = |n: usize| some_of(&(0..n).map(|i| format!("lib/{i}.luau")).collect::<Vec<_>>());
        assert_eq!([of(1), of(3), of(12)], ["lib/0.luau", "lib/0.luau, lib/1.luau, lib/2.luau", "lib/0.luau, lib/1.luau, lib/2.luau, +9"]);
    }

    #[test]
    fn pack_progress_notes_include_name_and_counts() {
        let checking = job_note(JobKind::Add, "CityPack", 0, 0);
        assert!(checking.contains("CityPack"));
        let adding = job_note(JobKind::Add, "CityPack", 12, 390);
        assert!(adding.contains("CityPack") && adding.contains("12") && adding.contains("390"));
        let off = job_note(JobKind::SwitchOff, "CityPack", 5, 10);
        assert!(off.contains("CityPack") && off.contains("5") && off.contains("10"));
    }
}
