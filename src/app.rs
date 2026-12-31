//! The window and everything behind it: the list of apps and their status,
//! checking and updating in the background, the plan, the editor and the
//! options. Work that waits on the network or the disk runs on threads and
//! comes back to the UI thread through `post`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};

use crate::config::{self, tilde, Settings, DIR_INFO};
use crate::update;
use crate::detect;
use crate::forge::{self, Offer, Remote, RepoInfo};
use crate::library::{
    self, App as LibApp, Channel, Deployment, IconSource, Kind, Library, Section, Source, GROUPINGS,
};
use crate::pattern;
use crate::ops::Step;
use crate::plan::{self, human_size, Pick, PlanContext, Prep, Task};
use crate::secret;
use crate::{
    About, Apps, AppRow, Cand, Confirm, DepRow, DirRow, EdDep, Editor, Extras, GroupRow, Groups, IconArt, MainWindow,
    PickOpt, Picker, PlanRow, PlanView, Prefs, Theme,
};

thread_local! {
    static APP: RefCell<Option<Rc<RefCell<App>>>> = const { RefCell::new(None) };
    static CURSOR: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0.0, 0.0)) };
    /// The window's place and size the last time it was neither maximized
    /// nor minimized: what to restore it to next time.
    static RESTORED: std::cell::Cell<Option<Geometry>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with the app on the UI thread (from any thread).
pub fn post(f: impl FnOnce(&mut App) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with_app(Box::new(f)));
}

fn with_app(f: Box<dyn FnOnce(&mut App)>) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let borrowed = app.try_borrow_mut();
    match borrowed {
        Ok(mut a) => f(&mut a),
        Err(_) => {
            drop(borrowed);
            slint::Timer::single_shot(Duration::from_millis(5), move || with_app(f));
        }
    }
}

/// Registers a callback that runs with the app borrowed (deferred a moment
/// if it is busy, as when a callback fires while another runs).
macro_rules! on {
    ($global:expr, $method:ident, |$a:ident $(, $arg:ident : $t:ty)*| $body:expr) => {{
        $global.$method(move |$($arg: $t),*| {
            with_app(Box::new(move |$a: &mut App| { $body; }));
        });
    }};
}

#[derive(Default, Clone)]
struct DepState {
    remote: Option<Remote>,
    error: Option<String>,
    checking: bool,
    /// What is being done to it now ("Downloading", "Installing").
    working: Option<String>,
    progress: Option<f32>,
}

impl DepState {
    /// A newer build is in progress, its file not uploaded yet.
    fn awaits_build(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| forge::awaits_build(&r.note))
            || self.error.as_deref().is_some_and(forge::awaits_build)
    }
}

/// How often an app with a build in progress is looked at again.
const WATCH_EVERY: Duration = Duration::from_secs(60);
/// When to stop looking (GitHub ends a job after 6 hours; a run waiting for
/// an approval could otherwise be watched for days).
const WATCH_FOR: Duration = Duration::from_secs(6 * 60 * 60);
/// Failed looks in a row (no connection, say) before giving up.
const WATCH_FAILURES: u32 = 5;

/// An app looked at again every minute, as a build of it is in progress.
struct Watch {
    since: Instant,
    /// The timer that counts: an older one that fires is ignored.
    serial: u64,
    failures: u32,
}

struct EditorState {
    /// Tells this opening of the editor from an earlier one, whose answers
    /// may still arrive.
    id: u64,
    app: LibApp,
    editing: bool,
    info: Option<RepoInfo>,
    offers: HashMap<String, Result<Offer, String>>,
    /// The channels being asked for their offer.
    loading: HashSet<String>,
    /// The workflows listed: the repository's, and any a deployment has set
    /// that is not (or not yet known to be) among them.
    workflows: Vec<String>,
    selected: usize,
    /// A new icon to save with the app.
    icon: Option<(Vec<u8>, String, IconSource)>,
    fetch_serial: u64,
    icon_serial: u64,
}

impl EditorState {
    fn new(id: u64, app: LibApp, editing: bool) -> EditorState {
        EditorState {
            id,
            app,
            editing,
            info: None,
            offers: HashMap::new(),
            loading: HashSet::new(),
            workflows: Vec::new(),
            selected: 0,
            icon: None,
            fetch_serial: 0,
            icon_serial: 0,
        }
    }

    fn all_workflows(&self) -> Vec<String> {
        let mut out = self.info.as_ref().map(|i| i.workflows.clone()).unwrap_or_default();
        for d in &self.app.deployments {
            if let Channel::Actions { workflow, .. } = &d.channel {
                if !workflow.is_empty() && !out.contains(workflow) {
                    out.push(workflow.clone());
                }
            }
        }
        out
    }
}

/// What applying a plan came to: each task, the files put in place, how it went.
type Applied = Vec<(Task, Vec<PathBuf>, Result<(), String>)>;

/// A plan being applied. Its results are kept here, so they are recorded
/// even when the window is closed before it is done.
struct Applying {
    thread: JoinHandle<()>,
    results: Arc<Mutex<Option<Applied>>>,
}

/// An app to take off the list, or one deployment of it.
#[derive(Clone)]
struct Removal {
    app: String,
    dep: Option<String>,
}

struct Pending {
    tasks: Vec<Task>,
    /// Taking this off the list once applied.
    remove: Option<Removal>,
}

struct PickState {
    queue: VecDeque<Pick>,
    current: Pick,
    checked: Vec<bool>,
    targets: Vec<(String, String)>,
    force: bool,
    ready: Vec<Task>,
}

/// A group being made or changed.
struct GroupEdit {
    /// Its name before (empty: a new one).
    old: String,
    /// The apps offered, by id, and whether each is in it.
    apps: Vec<(String, bool)>,
}

/// The orders the list can be sorted in: the setting's value, the label.
const SORTS: &[(&str, &str)] = &[
    ("added", "Date added"),
    ("name", "Name"),
    ("updated", "Last updated"),
    ("updates", "Updates first"),
    ("repo", "Repository"),
];

pub struct App {
    ui: slint::Weak<MainWindow>,
    settings: Settings,
    library: Library,
    token: Option<String>,
    token_store: Option<secret::Store>,
    token_note: String,
    /// The token can do more than Yoink needs.
    token_warning: Option<secret::Warning>,
    status: HashMap<(String, String), DepState>,
    rows: Rc<VecModel<AppRow>>,
    /// The library index of each row, in the order the list is sorted.
    order: Vec<usize>,
    /// How that order is split (none: it is not), and as the window has it.
    sections: Vec<Section>,
    group_rows: Rc<VecModel<GroupRow>>,
    group_edit: Option<GroupEdit>,
    icons: HashMap<String, (PathBuf, Image)>,
    editor: Option<EditorState>,
    pending: Option<Pending>,
    picking: Option<PickState>,
    confirm: Option<Removal>,
    /// The app whose additional downloads are listed.
    extras_of: Option<String>,
    busy: Option<Arc<AtomicBool>>,
    applying: Option<Applying>,
    /// A `yoink` command is changing the library: nothing here may until it
    /// is done and what it did is loaded.
    waiting: bool,
    checking: usize,
    /// The apps with a build in progress, by id.
    watches: HashMap<String, Watch>,
    watch_serial: u64,
    /// Yoink itself was updated (from the list): the executable a restart runs.
    restart_into: Option<PathBuf>,
    toast_serial: u64,
    editor_serial: u64,
}

/// The build check the owner's apps share (see `update.rs`): a notice, and its settings and Check
/// Now in About.
/// Installing is still the job of Yoink's own entry in the list. The returned timer keeps it going.
fn start_update_check(ui: &MainWindow) -> slint::Timer {
    let watch = Rc::new(RefCell::new(update::Watch::new(
        config::config_dir().join("update.json"),
        "singularity098/yoink",
        "Yoink",
        crate::VERSION,
    )));
    let show = {
        let ui = ui.as_weak();
        let watch = watch.clone();
        Rc::new(move || {
            let Some(ui) = ui.upgrade() else { return };
            let about = ui.global::<About>();
            let shown = watch.borrow_mut().shown();
            about.set_update_check(shown.check);
            about.set_update_dev(shown.dev);
            about.set_update_status(shown.status.into());
            about.set_update_newer(shown.newer);
            about.set_update_notice(shown.notice.into());
        })
    };
    let about = ui.global::<About>();
    about.on_set_update_check({
        let (watch, show) = (watch.clone(), show.clone());
        move |on| {
            watch.borrow_mut().set_enabled(on);
            show();
        }
    });
    about.on_set_update_dev({
        let (watch, show) = (watch.clone(), show.clone());
        move |dev| {
            watch.borrow_mut().set_dev(dev);
            show();
        }
    });
    about.on_check_update_now({
        let (watch, show) = (watch.clone(), show.clone());
        move || {
            watch.borrow_mut().check_now();
            show();
        }
    });
    about.on_open_update({
        let watch = watch.clone();
        move || open_url(&watch.borrow().page_url())
    });
    about.on_dismiss_update({
        let (watch, show) = (watch.clone(), show.clone());
        move || {
            watch.borrow_mut().dismiss();
            show();
        }
    });
    show();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(500), move || {
        if watch.borrow_mut().tick() {
            show();
        }
    });
    timer
}

pub fn run() -> anyhow::Result<()> {
    let settings = Settings::load();
    // A restart (after updating Yoink) opens its window even while the old
    // one is still closing.
    let restarted = std::env::var_os(RESTARTED).is_some();
    std::env::remove_var(RESTARTED);
    if settings.single_instance && !restarted && crate::single::hand_over(&config::config_dir(), &[]) {
        return Ok(());
    }
    crate::desktop::select_backend(settings.native_wayland, &settings.dirs);
    let ui = MainWindow::new()?;
    crate::icons::install(&ui);
    // From here on, commands that change the library refuse to run. One that
    // is running already is waited for.
    let alone = crate::ops::window_open().is_none();
    let _mark = crate::ops::WindowMark::set();
    let command = crate::ops::command_running().is_some();
    if alone && !command {
        plan::clear_staging();
    }

    let (token, token_store) = match secret::load() {
        Some((t, s)) => (Some(t), Some(s)),
        None => (None, None),
    };
    let app = Rc::new(RefCell::new(App {
        ui: ui.as_weak(),
        settings,
        library: Library::load(),
        token,
        token_store,
        token_note: String::new(),
        token_warning: None,
        status: HashMap::new(),
        rows: Rc::new(VecModel::default()),
        order: Vec::new(),
        sections: Vec::new(),
        group_rows: Rc::new(VecModel::default()),
        group_edit: None,
        icons: HashMap::new(),
        editor: None,
        pending: None,
        picking: None,
        confirm: None,
        extras_of: None,
        busy: None,
        applying: None,
        waiting: command,
        checking: 0,
        watches: HashMap::new(),
        watch_serial: 0,
        restart_into: None,
        toast_serial: 0,
        editor_serial: 0,
    }));
    APP.with(|a| *a.borrow_mut() = Some(app.clone()));
    // Later starts bring this window to the front.
    let _listening = {
        let window = ui.as_weak();
        crate::single::on_open(move |_| {
            if let Some(ui) = window.upgrade() {
                crate::single::raise(ui.window());
            }
        });
        crate::single::listen(&config::config_dir())
    };
    connect(&ui);
    let _update_timer = start_update_check(&ui);
    {
        let mut a = app.borrow_mut();
        a.init_ui();
        a.retire_menu_entry();
        if let Some(t) = a.token.clone() {
            check_token(t);
        }
        if a.waiting {
            a.wait_for_command();
        } else {
            a.library_ready();
        }
    }
    {
        // The size and place it had when last not maximized, so
        // un-maximizing goes back there too. Both are set before it shows
        // (no jump), and the size and maximizing again once winit has made
        // the window: showing resets the width to the preferred one, and a
        // window manager can miss a maximize asked for before the window is
        // mapped.
        let a = app.borrow();
        let size = slint::LogicalSize::new(a.settings.width.max(720.0), a.settings.height.max(480.0));
        ui.window().set_size(size);
        if let (Some(x), Some(y)) = (a.settings.x, a.settings.y) {
            ui.window().set_position(slint::PhysicalPosition::new(x, y));
        }
        if a.settings.maximized {
            ui.window().set_maximized(true);
            ui.set_window_maximized(true);
        }
        let maximized = a.settings.maximized;
        ui.show()?;
        // Once the window exists, as winit makes it only after the event loop
        // starts.
        let weak = ui.as_weak();
        let _ = slint::spawn_local(async move {
            use slint::winit_030::WinitWindowAccessor;
            let Some(ui) = weak.upgrade() else { return };
            if ui.window().winit_window().await.is_err() {
                return;
            }
            if maximized {
                // To winit directly: Slint takes it as maximized already.
                ui.window().with_winit_window(|w| w.set_maximized(true));
            } else {
                ui.window().set_size(size);
                with_app(Box::new(|a: &mut App| a.keep_on_screen()));
            }
        });
    }
    slint::run_event_loop()?;
    if let Ok(mut a) = app.try_borrow_mut() {
        // Closed while a plan was being applied: what it did is recorded.
        a.finish_applying();
        a.remember_window();
        a.save_settings();
    }
    APP.with(|a| *a.borrow_mut() = None);
    Ok(())
}

fn connect(ui: &MainWindow) {
    let apps = ui.global::<Apps>();
    on!(apps, on_add, |a| a.open_editor(None));
    on!(apps, on_check_all, |a| a.check_all());
    on!(apps, on_update_all, |a| a.update_all());
    // The list's callbacks give a row; the library is indexed by app.
    on!(apps, on_update, |a, i: i32| a.update_app(a.lib_index(i), false));
    on!(apps, on_force, |a, i: i32| a.update_app(a.lib_index(i), true));
    on!(apps, on_check, |a, i: i32| {
        if let Some(id) = a.library.apps.get(a.lib_index(i)).map(|x| x.id.clone()) {
            a.check_app(&id);
        }
    });
    on!(apps, on_edit, |a, i: i32| a.open_editor(Some(a.lib_index(i))));
    on!(apps, on_remove, |a, i: i32| a.ask_remove(a.lib_index(i), None));
    on!(apps, on_add_extra, |a, i: i32| a.add_extra(a.lib_index(i)));
    on!(apps, on_show_extras, |a, i: i32| {
        a.extras_of = a.library.apps.get(a.lib_index(i)).map(|x| x.id.clone());
        a.sync_extras();
    });
    let x = ui.global::<Extras>();
    on!(x, on_add, |a| {
        if let Some(i) = a.close_extras() {
            a.add_extra(i);
        }
    });
    on!(x, on_fetch, |a, i: i32| a.fetch_extra(i as usize));
    on!(x, on_edit, |a, i: i32| a.edit_extra(i as usize));
    on!(x, on_remove, |a, i: i32| a.remove_extra(i as usize));
    on!(x, on_close, |a| a.close_extras());
    on!(apps, on_set_sort, |a, i: i32| a.set_sort(i));
    on!(apps, on_set_sort_reversed, |a, v: bool| {
        a.settings.sort_reversed = v;
        a.save_settings();
        a.sync_sort();
        a.refresh_rows();
    });
    on!(apps, on_set_group_by, |a, i: i32| a.set_group_by(i));
    on!(apps, on_fold, |a, i: i32| a.fold(i as usize));
    on!(apps, on_new_group, |a| a.open_group(None));
    on!(apps, on_edit_group, |a, i: i32| {
        if let Some(name) = a.sections.get(i as usize).map(|s| s.name.clone()) {
            a.open_group(Some(name));
        }
    });
    let g = ui.global::<Groups>();
    on!(g, on_toggle, |a, i: i32| a.group_toggle(i as usize));
    on!(g, on_save, |a| a.group_save());
    on!(g, on_disband, |a| a.group_disband());
    on!(g, on_cancel, |a| a.close_group());
    on!(apps, on_open_page, |a, i: i32| {
        if let Some(app) = a.library.apps.get(a.lib_index(i)) {
            open_url(&app.source.web_url());
        }
    });
    on!(apps, on_restart, |a| a.restart());
    on!(apps, on_cancel_busy, |a| {
        if a.waiting {
            a.occupied();
        } else if a.applying.is_some() {
            a.toast("Files are being put in place: that is not stopped halfway", false);
        } else if let Some(c) = &a.busy {
            c.store(true, Ordering::Relaxed);
        }
    });

    let about = ui.global::<About>();
    about.set_version(update::version_line(crate::VERSION, update::build(), update::channel()).into());
    about.on_open_page(|| open_url(env!("CARGO_PKG_REPOSITORY")));

    let p = ui.global::<Prefs>();
    on!(p, on_set_dir, |a, id: SharedString, path: SharedString| a.set_dir(&id, &path));
    on!(p, on_choose_dir, |a, id: SharedString| a.choose_dir(id.to_string()));
    on!(p, on_save_token, |a, t: SharedString| a.save_token(&t));
    on!(p, on_clear_token, |a| {
        secret::clear();
        a.token = None;
        a.token_store = None;
        a.token_note.clear();
        a.token_warning = None;
        a.sync_prefs();
        a.toast("Token removed", false);
    });
    on!(p, on_dismiss_token_warning, |a| {
        if let Some(t) = &a.token {
            a.settings.token_warning_dismissed = secret::fingerprint(t);
            a.save_settings();
            a.sync_prefs();
        }
    });
    on!(p, on_set_theme, |a, i: i32| a.set_theme(i));
    on!(p, on_set_flag, |a, id: SharedString, v: bool| a.set_flag(&id, v));
    on!(p, on_add_self, |a| a.add_self());
    on!(p, on_set_plasma, |a, v: bool| a.set_plasma(v));

    let e = ui.global::<Editor>();
    on!(e, on_fetch, |a| a.editor_fetch());
    on!(e, on_select_dep, |a, i: i32| a.editor_select(i as usize));
    on!(e, on_add_dep, |a| a.editor_add_dep(false));
    on!(e, on_add_extra, |a| a.editor_add_dep(true));
    on!(e, on_set_extra, |a, v: bool| a.editor_set_extra(v));
    on!(e, on_remove_dep, |a, i: i32| a.editor_remove_dep(i as usize));
    on!(e, on_load_offer, |a| a.editor_load_offer());
    on!(e, on_pick_cand, |a, i: i32| a.editor_pick(i as usize));
    on!(e, on_set_kind, |a, k: i32| a.editor_set_kind(k as usize));
    on!(e, on_forget_inner, |a| {
        a.editor_commit();
        if let Some(ed) = &mut a.editor {
            if let Some(d) = ed.app.deployments.get_mut(ed.selected) {
                d.inner.clear();
                d.vst2.clear();
            }
        }
        a.editor_show_dep();
    });
    on!(e, on_choose_icon, |a| a.editor_choose_icon());
    on!(e, on_repo_icon, |a| a.editor_repo_icon());
    on!(e, on_url_icon, |a| a.editor_url_icon());
    on!(e, on_save, |a| a.editor_save());
    on!(e, on_cancel, |a| a.close_editor());

    let pv = ui.global::<PlanView>();
    on!(pv, on_apply, |a| a.apply_plan());
    on!(pv, on_cancel, |a| a.cancel_plan());

    let pk = ui.global::<Picker>();
    on!(pk, on_toggle, |a, i: i32| a.picker_toggle(i as usize));
    on!(pk, on_confirm, |a| a.picker_confirm());
    on!(pk, on_cancel, |a| a.picker_cancel());

    let c = ui.global::<Confirm>();
    on!(c, on_remove_files, |a| a.remove_files());
    on!(c, on_forget, |a| a.forget_app());
    on!(c, on_cancel, |a| {
        a.confirm = None;
        if let Some(ui) = a.ui.upgrade() {
            ui.global::<Confirm>().set_shown(false);
        }
    });

    // The window.
    on!(ui, on_start_drag, |a| {
        a.with_winit(|w| {
            let _ = w.drag_window();
        });
        a.release_pointer();
    });
    on!(ui, on_start_resize, |a, dir: SharedString| {
        use slint::winit_030::winit::window::ResizeDirection as D;
        let d = match dir.as_str() {
            "n" => D::North,
            "s" => D::South,
            "e" => D::East,
            "w" => D::West,
            "ne" => D::NorthEast,
            "nw" => D::NorthWest,
            "se" => D::SouthEast,
            _ => D::SouthWest,
        };
        a.with_winit(|w| {
            let _ = w.drag_resize_window(d);
        });
        a.release_pointer();
    });
    on!(ui, on_minimize_window, |a| {
        if let Some(ui) = a.ui.upgrade() {
            ui.window().set_minimized(true);
        }
    });
    on!(ui, on_toggle_maximize, |a| {
        if let Some(ui) = a.ui.upgrade() {
            let m = !ui.window().is_maximized();
            ui.window().set_maximized(m);
            ui.set_window_maximized(m);
        }
    });
    on!(ui, on_close_window, |a| {
        a.remember_window();
        a.save_settings();
        let _ = slint::quit_event_loop();
    });
    {
        use slint::winit_030::winit::event::WindowEvent;
        use slint::winit_030::{EventResult, WinitWindowAccessor};
        let weak = ui.as_weak();
        ui.window().on_winit_window_event(move |w, e| {
            match e {
                WindowEvent::CursorMoved { position, .. } => {
                    let s = w.scale_factor();
                    CURSOR.with(|c| c.set((position.x as f32 / s, position.y as f32 / s)));
                }
                WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                    w.with_winit_window(note_geometry);
                    // Maximised or restored however it happened (the window
                    // manager too: dragging a maximised window's title bar
                    // restores it), so the restore button and the resize
                    // edges follow.
                    let mut maximized = None;
                    w.with_winit_window(|w| {
                        if w.is_minimized() != Some(true) {
                            maximized = Some(w.is_maximized());
                        }
                    });
                    if let (Some(m), Some(ui)) = (maximized, weak.upgrade()) {
                        if ui.get_window_maximized() != m {
                            ui.set_window_maximized(m);
                        }
                    }
                }
                _ => {}
            }
            EventResult::Propagate
        });
    }
    ui.window().on_close_requested(|| {
        with_app(Box::new(|a: &mut App| {
            a.remember_window();
            a.save_settings();
        }));
        slint::CloseRequestResponse::HideWindow
    });
    let _ = ui.global::<IconArt>();
}

fn open_url(url: &str) {
    if let Err(e) = std::process::Command::new("xdg-open").arg(url).spawn() {
        log::warn!("could not open {url}: {e}");
    }
}

fn channel_key(c: &Channel) -> String {
    match c {
        Channel::Releases { prerelease } => format!("r:{prerelease}"),
        Channel::Actions { workflow, branch } => format!("a:{workflow}:{branch}"),
    }
}

/// Checks the token in the background, and shows what GitHub said and any
/// warning in Options.
fn check_token(token: String) {
    std::thread::spawn(move || {
        let c = secret::check(&token);
        post(move |a| {
            // Only if it is still the token saved.
            if a.token.as_deref() == Some(token.as_str()) {
                a.token_note = c.note;
                a.token_warning = c.warning;
                a.sync_prefs();
            }
        });
    });
}

/// Set for the new Yoink a restart starts (see `run`).
const RESTARTED: &str = "YOINK_RESTARTED";

/// Starts `exe` on its own. Yoink's files are its own, so a missing
/// executable bit is put back first (a plain copy can lose it); a folder
/// mounted `noexec` still refuses, and says so.
fn spawn_exe(exe: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(m) = std::fs::metadata(exe) {
        let mode = m.permissions().mode();
        if mode & 0o100 == 0 {
            let _ = std::fs::set_permissions(exe, std::fs::Permissions::from_mode(mode | 0o755));
        }
    }
    let mut cmd = std::process::Command::new(exe);
    cmd.env(RESTARTED, "1");
    // Not the old AppImage's mount: the new one sets these itself.
    for var in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
        cmd.env_remove(var);
    }
    match cmd.spawn() {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Err(std::io::Error::new(
            e.kind(),
            format!("{e} (is its folder mounted noexec?)"),
        )),
        Err(e) => Err(e),
    }
}

/// The first line of an error, for a status line.
fn short(e: &anyhow::Error) -> String {
    let s = e.to_string();
    s.lines().next().unwrap_or("").to_string()
}

fn chain(e: &anyhow::Error) -> String {
    format!("{e:#}")
}

impl App {
    fn ui(&self) -> MainWindow {
        self.ui.upgrade().expect("the window")
    }

    fn init_ui(&mut self) {
        let ui = self.ui();
        ui.global::<Apps>().set_rows(ModelRc::from(self.rows.clone()));
        let names: Vec<SharedString> = ui.global::<Theme>().get_names().iter().collect();
        let theme = names
            .iter()
            .position(|n| n.as_str() == self.settings.theme)
            .or_else(|| names.iter().position(|n| n.as_str() == "Iris"))
            .unwrap_or(0);
        ui.global::<Theme>().set_index(theme as i32);
        ui.set_hover_opens(self.settings.hover_opens);
        ui.global::<Apps>().set_sort_names(ModelRc::new(VecModel::from(
            SORTS.iter().map(|s| SharedString::from(s.1)).collect::<Vec<_>>(),
        )));
        ui.global::<Apps>().set_groups(ModelRc::from(self.group_rows.clone()));
        ui.global::<Apps>().set_group_names(ModelRc::new(VecModel::from(
            GROUPINGS.iter().map(|g| SharedString::from(g.1)).collect::<Vec<_>>(),
        )));
        self.sync_sort();
        // The synced settings may name another desktop entries folder than
        // this computer's Plasma script adds.
        if let Err(e) = crate::plasma::follow(&self.settings.dirs) {
            log::warn!("could not update the Plasma script: {e:#}");
        }
        self.refresh_rows();
        self.sync_prefs();
    }

    // ------------------------------------------------------------ the list

    fn icon_for(&mut self, app: &LibApp) -> Option<Image> {
        let path = app.icon_path()?;
        if let Some((p, img)) = self.icons.get(&app.id) {
            if *p == path {
                return Some(img.clone());
            }
        }
        let img = crate::icons::smooth(Image::load_from_path(&path).ok()?, self.icon_px());
        self.icons.insert(app.id.clone(), (path, img.clone()));
        Some(img)
    }

    /// The size app icons are drawn at, in physical pixels (the largest
    /// shown: 56 px tile in the editor, the image 84% of it).
    fn icon_px(&self) -> u32 {
        let scale = self.ui.upgrade().map(|u| u.window().scale_factor()).unwrap_or(1.0);
        (48.0 * scale.max(1.0)).ceil() as u32
    }

    fn dep_row(&self, app: &LibApp, d: &Deployment) -> DepRow {
        let st = self
            .status
            .get(&(app.id.clone(), d.id.clone()))
            .cloned()
            .unwrap_or_default();
        let installed = d.installed.as_ref().map(|i| i.version.clone()).unwrap_or_default();
        let latest = st.remote.as_ref().map(|r| r.version.clone()).unwrap_or_default();
        let missing = if app.is_extra(d) { "not downloaded" } else { "not installed" };
        let (tone, status) = if let Some(w) = &st.working {
            (3, w.clone())
        } else if st.checking {
            (0, "checking…".to_string())
        } else if let Some(e) = &st.error {
            (4, e.clone())
        } else if let Some(r) = &st.remote {
            match &d.installed {
                None => (5, format!("{missing} · {}", human_size(r.size))),
                Some(i) if i.key == r.key => (1, "up to date".into()),
                Some(_) => (2, format!("update · {}", human_size(r.size))),
            }
        } else if d.installed.is_none() {
            (5, missing.into())
        } else {
            (0, String::new())
        };
        let mut note = st.remote.as_ref().map(|r| r.note.clone()).unwrap_or_default();
        if self.watches.contains_key(&app.id) && forge::awaits_build(&note) {
            // Short, as the list has little room for it.
            note = note
                .replace("a newer build", "waiting for a newer build")
                .replace(") is in progress", ")");
        }
        DepRow {
            label: d.label().into(),
            file: match &st.remote {
                _ if !d.inner.is_empty() => &d.inner,
                Some(r) => &r.file_name,
                None => &d.pattern,
            }
            .into(),
            installed: installed.into(),
            latest: latest.into(),
            status: status.into(),
            tone,
            progress: st.progress.unwrap_or(-1.0),
            note_stands_out: forge::note_stands_out(&note),
            note: note.into(),
        }
    }

    fn app_row(&mut self, i: usize) -> AppRow {
        let app = self.library.apps[i].clone();
        // An additional download has a line only while it is worked on, for
        // its progress; the icon by the name stands for it otherwise.
        let (mut deps, mut extras) = (Vec::new(), Vec::new());
        for d in &app.deployments {
            let row = self.dep_row(&app, d);
            if app.is_extra(d) {
                extras.push(row.clone());
                if row.tone != 3 {
                    continue;
                }
            }
            deps.push(row);
        }
        let failed = extras.iter().any(|r| r.tone == 4);
        let fresh = extras.iter().any(|r| r.tone == 2 || (r.tone == 5 && !r.latest.is_empty()));
        let extras_tip = format!(
            "Also downloads {} more file{}{}",
            extras.len(),
            if extras.len() == 1 { "" } else { "s" },
            if failed {
                ": one failed"
            } else if fresh {
                ": one is new"
            } else {
                ""
            }
        );
        let busy = deps.iter().any(|d| d.tone == 3);
        // The same rule as Update all: something newer upstream, or not
        // installed yet (an error since does not hide it, so it can be
        // retried).
        let updatable = self.is_updatable(&app);
        let icon = self.icon_for(&app);
        AppRow {
            id: app.id.clone().into(),
            name: app.name.clone().into(),
            repo: app.source.label().into(),
            has_icon: icon.is_some(),
            icon: icon.unwrap_or_default(),
            letter: app
                .name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default()
                .into(),
            deps: ModelRc::new(VecModel::from(deps)),
            extras: extras.len() as i32,
            extras_tip: extras_tip.into(),
            extras_tone: if failed {
                4
            } else if fresh {
                2
            } else {
                0
            },
            busy,
            updatable,
        }
    }

    /// The same rule as Update all: something newer upstream, or not
    /// installed yet.
    fn is_updatable(&self, app: &crate::library::App) -> bool {
        app.deployments.iter().any(|d| {
            d.installed.is_none()
                || self
                    .status
                    .get(&(app.id.clone(), d.id.clone()))
                    .and_then(|s| s.remote.as_ref())
                    .is_some_and(|r| d.installed.as_ref().is_some_and(|i| i.key != r.key))
        })
    }

    /// The library indexes in the order the list shows them, and how that is
    /// split into groups.
    fn grouped_order(&self) -> (Vec<usize>, Vec<Section>) {
        self.library.sections(&self.settings.group_by, &self.sorted_order())
    }

    /// The library indexes in the order picked, before grouping.
    fn sorted_order(&self) -> Vec<usize> {
        use std::cmp::Ordering as O;
        let apps = &self.library.apps;
        let name = |i: usize| apps[i].name.to_lowercase();
        let when = |i: usize| {
            apps[i]
                .deployments
                .iter()
                .filter_map(|d| d.installed.as_ref().map(|x| x.when))
                .max()
                .unwrap_or(0)
        };
        let mut order: Vec<usize> = (0..apps.len()).collect();
        let by_name = |a: usize, b: usize| name(a).cmp(&name(b)).then(a.cmp(&b));
        let cmp: Box<dyn Fn(usize, usize) -> O> = match self.settings.sort.as_str() {
            "name" => Box::new(by_name),
            // Newest first.
            "updated" => Box::new(move |a, b| when(b).cmp(&when(a)).then_with(|| by_name(a, b))),
            "updates" => Box::new(move |a, b| {
                self.is_updatable(&apps[b])
                    .cmp(&self.is_updatable(&apps[a]))
                    .then_with(|| by_name(a, b))
            }),
            "repo" => Box::new(move |a, b| {
                apps[a]
                    .source
                    .label()
                    .to_lowercase()
                    .cmp(&apps[b].source.label().to_lowercase())
                    .then_with(|| by_name(a, b))
            }),
            // The order they were added in.
            _ => Box::new(|a: usize, b: usize| a.cmp(&b)),
        };
        order.sort_by(|&a, &b| cmp(a, b));
        if self.settings.sort_reversed {
            order.reverse();
        }
        order
    }

    /// The library index of a row of the list.
    fn lib_index(&self, row: i32) -> usize {
        self.order.get(row as usize).copied().unwrap_or(usize::MAX)
    }

    fn sync_sort(&self) {
        let ui = self.ui();
        let apps = ui.global::<Apps>();
        let i = SORTS.iter().position(|s| s.0 == self.settings.sort).unwrap_or(0);
        apps.set_sort(i as i32);
        apps.set_sort_reversed(self.settings.sort_reversed);
        let i = GROUPINGS.iter().position(|g| g.0 == self.settings.group_by).unwrap_or(0);
        apps.set_group_by(i as i32);
    }

    fn set_sort(&mut self, i: i32) {
        let Some(s) = SORTS.get(i as usize) else { return };
        self.settings.sort = s.0.to_string();
        self.save_settings();
        self.sync_sort();
        self.refresh_rows();
    }

    // -------------------------------------------------------------- groups

    fn set_group_by(&mut self, i: i32) {
        let Some(g) = GROUPINGS.get(i as usize) else { return };
        self.settings.group_by = g.0.to_string();
        self.save_settings();
        self.sync_sort();
        self.refresh_rows();
        if g.0 == "group" && self.library.groups().is_empty() {
            self.toast("You have no groups yet: make one with Groups → New group…", false);
        }
    }

    fn fold(&mut self, i: usize) {
        let Some(key) = self.sections.get(i).map(|s| s.key.clone()) else { return };
        let folded = &mut self.settings.collapsed;
        match folded.iter().position(|k| *k == key) {
            Some(at) => {
                folded.remove(at);
            }
            None => folded.push(key),
        }
        self.save_settings();
        self.sync_groups();
    }

    /// The sections into the window: only what changed, as replacing a section
    /// makes its cards anew.
    fn sync_groups(&self) {
        let rows: Vec<GroupRow> = if self.sections.is_empty() {
            // One without a name line, holding everything.
            vec![GroupRow { len: self.order.len() as i32, ..Default::default() }]
        } else {
            self.sections
                .iter()
                .map(|s| GroupRow {
                    name: s.name.clone().into(),
                    header: true,
                    editable: self.settings.group_by == "group" && !s.name.is_empty(),
                    start: s.start as i32,
                    len: s.len as i32,
                    updates: self.order[s.start..s.start + s.len]
                        .iter()
                        .map(|&i| &self.library.apps[i])
                        .filter(|a| a.deployments.iter().any(|d| self.dep_row(a, d).tone == 2))
                        .count() as i32,
                    collapsed: self.settings.collapsed.contains(&s.key),
                })
                .collect()
        };
        if self.group_rows.row_count() != rows.len() {
            self.group_rows.set_vec(rows);
            return;
        }
        for (i, row) in rows.into_iter().enumerate() {
            if self.group_rows.row_data(i).as_ref() != Some(&row) {
                self.group_rows.set_row_data(i, row);
            }
        }
    }

    /// Opens the dialog on a group (None: to make one).
    fn open_group(&mut self, name: Option<String>) {
        if self.waiting {
            self.occupied();
            return;
        }
        let old = name.unwrap_or_default();
        let mut apps: Vec<&LibApp> = self.library.apps.iter().collect();
        apps.sort_by_key(|a| a.name.to_lowercase());
        let apps = apps
            .into_iter()
            .map(|a| (a.id.clone(), !old.is_empty() && library::same_name(&a.group, &old)))
            .collect();
        let ui = self.ui();
        let g = ui.global::<Groups>();
        g.set_editing(!old.is_empty());
        g.set_name(old.clone().into());
        g.set_error("".into());
        self.group_edit = Some(GroupEdit { old, apps });
        self.sync_group_edit();
        g.set_shown(true);
    }

    fn sync_group_edit(&self) {
        let Some(edit) = &self.group_edit else { return };
        let options: Vec<PickOpt> = edit
            .apps
            .iter()
            .filter_map(|(id, checked)| self.library.app(id).map(|a| (a, *checked)))
            .map(|(a, checked)| {
                let elsewhere = !a.group.is_empty() && !library::same_name(&a.group, &edit.old);
                PickOpt {
                    text: if elsewhere {
                        format!("{}  ({}, now in {})", a.name, a.source.label(), a.group)
                    } else {
                        format!("{}  ({})", a.name, a.source.label())
                    }
                    .into(),
                    checked,
                }
            })
            .collect();
        self.ui().global::<Groups>().set_options(ModelRc::new(VecModel::from(options)));
    }

    fn group_toggle(&mut self, i: usize) {
        if let Some((_, checked)) = self.group_edit.as_mut().and_then(|e| e.apps.get_mut(i)) {
            *checked = !*checked;
            self.sync_group_edit();
        }
    }

    fn group_save(&mut self) {
        let Some(edit) = &self.group_edit else { return };
        let ui = self.ui();
        let g = ui.global::<Groups>();
        let typed = g.get_name().split_whitespace().collect::<Vec<_>>().join(" ");
        let taken = self
            .library
            .groups()
            .into_iter()
            .any(|x| library::same_name(&x, &typed) && !library::same_name(&x, &edit.old));
        let members: Vec<String> = edit.apps.iter().filter(|a| a.1).map(|a| a.0.clone()).collect();
        let error = if typed.is_empty() {
            "Give the group a name".to_string()
        } else if taken {
            format!("There is a group called {typed} already: edit that one, or pick another name")
        } else if members.is_empty() {
            "Tick at least one app: a group without any goes away".to_string()
        } else {
            String::new()
        };
        if !error.is_empty() {
            g.set_error(error.into());
            return;
        }
        let old = edit.old.clone();
        // Folded away under its old name: still so under the new one.
        let key = |name: &str| format!("group:{}", name.to_lowercase());
        for k in self.settings.collapsed.iter_mut().filter(|k| !old.is_empty() && **k == key(&old)) {
            *k = key(&typed);
        }
        self.library.set_group(&old, &typed, &members);
        // Made to be seen.
        self.settings.group_by = "group".into();
        self.group_changed();
    }

    fn group_disband(&mut self) {
        let Some(edit) = &self.group_edit else { return };
        let old = edit.old.clone();
        self.library.set_group(&old, "", &[]);
        self.group_changed();
        self.toast(&format!("The group {old} is gone; its apps are still in the list"), false);
    }

    fn group_changed(&mut self) {
        self.close_group();
        self.save_settings();
        self.save_library();
        self.sync_sort();
        self.refresh_rows();
    }

    fn close_group(&mut self) {
        self.group_edit = None;
        self.ui().global::<Groups>().set_shown(false);
    }

    fn refresh_rows(&mut self) {
        (self.order, self.sections) = self.grouped_order();
        let rows: Vec<AppRow> = self.order.clone().into_iter().map(|i| self.app_row(i)).collect();
        self.rows.set_vec(rows);
        self.sync_extras();
        self.refresh_summary();
        self.sync_self();
    }

    fn refresh_app(&mut self, id: &str) {
        let Some(i) = self.library.apps.iter().position(|a| a.id == id) else {
            return;
        };
        // A change that moves the app (its update came, a check found
        // one) redraws the list in the new order.
        if self.grouped_order() != (self.order.clone(), self.sections.clone()) {
            self.refresh_rows();
            return;
        }
        let row = self.app_row(i);
        match self.order.iter().position(|&x| x == i) {
            Some(r) if r < self.rows.row_count() => self.rows.set_row_data(r, row),
            _ => self.refresh_rows(),
        }
        if self.extras_of.as_deref() == Some(id) {
            self.sync_extras();
        }
        self.refresh_summary();
    }

    // ------------------------------------------------ additional downloads

    /// The additional downloads into their dialog, which closes when the app
    /// has none (any more).
    fn sync_extras(&mut self) {
        let Some(id) = &self.extras_of else { return };
        let app = self.library.app(id);
        let rows: Vec<DepRow> = app
            .iter()
            .flat_map(|a| a.deployments.iter().filter(|d| a.is_extra(d)).map(|d| self.dep_row(a, d)))
            .collect();
        if rows.is_empty() {
            self.close_extras();
            return;
        }
        let ui = self.ui();
        let x = ui.global::<Extras>();
        x.set_name(app.map(|a| a.name.clone()).unwrap_or_default().into());
        x.set_rows(ModelRc::new(VecModel::from(rows)));
        x.set_shown(true);
    }

    /// Closes the dialog; the library index of the app it was about.
    fn close_extras(&mut self) -> Option<usize> {
        self.ui().global::<Extras>().set_shown(false);
        let id = self.extras_of.take()?;
        self.library.apps.iter().position(|a| a.id == id)
    }

    /// Closes the dialog to do something with the row `i` of it: the app's
    /// library index and the deployment.
    fn take_extra(&mut self, i: usize) -> Option<(usize, Deployment)> {
        let index = self.close_extras()?;
        let app = &self.library.apps[index];
        let dep = app.deployments.iter().filter(|d| app.is_extra(d)).nth(i)?.clone();
        Some((index, dep))
    }

    fn add_extra(&mut self, index: usize) {
        if self.open_editor(Some(index)) {
            self.editor_add_dep(true);
        }
    }

    /// Downloads it: its new build, or the current one again.
    fn fetch_extra(&mut self, i: usize) {
        let Some((index, dep)) = self.take_extra(i) else { return };
        let app = &self.library.apps[index];
        let again = self.dep_row(app, &dep).tone == 1;
        self.prepare(vec![(app.id.clone(), dep.id)], again);
    }

    fn edit_extra(&mut self, i: usize) {
        let Some((index, dep)) = self.take_extra(i) else { return };
        if self.open_editor(Some(index)) {
            let at = self.library.apps[index].deployments.iter().position(|d| d.id == dep.id);
            self.editor_select(at.unwrap_or(0));
        }
    }

    fn remove_extra(&mut self, i: usize) {
        let Some((index, dep)) = self.take_extra(i) else { return };
        self.ask_remove(index, Some(dep.id));
    }

    fn updatable_targets(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for app in &self.library.apps {
            for d in &app.deployments {
                let st = self.status.get(&(app.id.clone(), d.id.clone()));
                let remote = st.and_then(|s| s.remote.as_ref());
                let update = match (&d.installed, remote) {
                    (None, Some(_)) => true,
                    (Some(i), Some(r)) => i.key != r.key,
                    _ => false,
                };
                if update {
                    out.push((app.id.clone(), d.id.clone()));
                }
            }
        }
        out
    }

    fn refresh_summary(&mut self) {
        let ui = self.ui();
        let n = self.updatable_targets().len();
        let apps = ui.global::<Apps>();
        apps.set_updates(n as i32);
        self.sync_groups();
        apps.set_checking(self.checking > 0);
        apps.set_busy(self.busy.is_some() || self.waiting);
        let count = self.library.apps.len();
        let sub = if count == 0 {
            String::new()
        } else if self.checking > 0 {
            format!("{count} app{} · checking…", if count == 1 { "" } else { "s" })
        } else if n > 0 {
            format!(
                "{count} app{} · {n} update{}",
                if count == 1 { "" } else { "s" },
                if n == 1 { "" } else { "s" }
            )
        } else {
            format!("{count} app{}", if count == 1 { "" } else { "s" })
        };
        ui.set_subtitle(sub.into());
        let (summary, tone) = self.overall_status();
        apps.set_summary(summary.into());
        apps.set_summary_tone(tone);
    }

    /// One status for the whole list, toned like a deployment's (see
    /// DepRow): what is under way first, then updates, errors, not
    /// installed, not checked, and else "Everything up to date".
    fn overall_status(&self) -> (String, i32) {
        let plural = |n: usize, one: &str, many: &str| {
            format!("{n} {}", if n == 1 { one } else { many })
        };
        if self.library.apps.is_empty() {
            return (String::new(), 0);
        }
        let mut counts = [0usize; 6];
        for app in &self.library.apps {
            for d in &app.deployments {
                let tone = self.dep_row(app, d).tone;
                counts[tone.clamp(0, 5) as usize] += 1;
            }
        }
        let [unknown, _ok, updates, working, errors, missing] = counts;
        if working > 0 {
            return (format!("Working on {}…", plural(working, "deployment", "deployments")), 3);
        }
        if self.checking > 0 {
            return ("Checking for updates…".into(), 3);
        }
        let mut parts = Vec::new();
        if updates > 0 {
            parts.push(format!("{} available", plural(updates, "update", "updates")));
        }
        if errors > 0 {
            parts.push(plural(errors, "error", "errors"));
        }
        if missing > 0 {
            parts.push(format!("{missing} not installed"));
        }
        if unknown > 0 && parts.is_empty() {
            parts.push(format!("{unknown} not checked yet"));
        }
        let tone = if updates > 0 {
            2
        } else if errors > 0 {
            4
        } else if missing > 0 {
            5
        } else if unknown > 0 {
            0
        } else {
            return ("Everything up to date".into(), 1);
        };
        (parts.join(" · "), tone)
    }

    fn set_busy_text(&self, text: &str) {
        self.ui().global::<Apps>().set_busy_text(text.into());
    }

    fn toast(&mut self, text: &str, error: bool) {
        let ui = self.ui();
        ui.set_toast(text.into());
        ui.set_toast_error(error);
        self.toast_serial += 1;
        let serial = self.toast_serial;
        let secs = if error { 12 } else { 6 };
        slint::Timer::single_shot(Duration::from_secs(secs), move || {
            with_app(Box::new(move |a: &mut App| {
                if a.toast_serial == serial {
                    a.ui().set_toast("".into());
                }
            }));
        });
    }

    fn save_library(&mut self) {
        if let Err(e) = self.library.save() {
            self.toast(&format!("Could not save the library: {e:#}"), true);
        }
    }

    /// The start's work on the library.
    fn library_ready(&mut self) {
        if crate::ops::refresh_own_icon(&mut self.library) {
            self.save_library();
            self.refresh_rows();
        }
        if self.settings.check_on_startup {
            self.check_all();
        }
    }

    /// Looks every second whether the command running when the window opened
    /// is done, then loads what it changed.
    fn wait_for_command(&mut self) {
        if crate::ops::command_running().is_some() {
            self.set_busy_text("A yoink command is running…");
            slint::Timer::single_shot(Duration::from_secs(1), || {
                with_app(Box::new(|a: &mut App| a.wait_for_command()));
            });
            return;
        }
        self.waiting = false;
        self.library = Library::load();
        self.refresh_rows();
        self.library_ready();
    }

    /// Whether something is under way that a change to the library would get
    /// in the way of; says so.
    fn occupied(&mut self) -> bool {
        if self.waiting {
            self.toast("A yoink command is changing your apps: wait for it to finish", false);
        } else if self.busy.is_some() {
            self.toast("Already working on something: wait for it to finish", false);
        }
        self.waiting || self.busy.is_some()
    }

    // ------------------------------------------------------------ checking

    fn check_all(&mut self) {
        if self.checking > 0 {
            return;
        }
        let ids: Vec<String> = self.library.apps.iter().map(|a| a.id.clone()).collect();
        for id in ids {
            self.check_app(&id);
        }
    }

    fn check_app(&mut self, id: &str) {
        let Some(app) = self.library.app(id).cloned() else {
            return;
        };
        if app.deployments.is_empty() || self.waiting {
            return;
        }
        for d in &app.deployments {
            let st = self.status.entry((app.id.clone(), d.id.clone())).or_default();
            st.checking = true;
            st.error = None;
        }
        self.checking += 1;
        self.refresh_app(id);
        let token = self.token.clone();
        std::thread::spawn(move || {
            let forge = forge::forge(&app.source, token);
            let mut results = Vec::new();
            for d in &app.deployments {
                let r = forge
                    .resolve(&d.channel, &d.pattern)
                    .map_err(|e| short(&e));
                results.push((d.clone(), r));
            }
            let icon = if app.icon_auto && app.icon_source != IconSource::Custom {
                forge
                    .icon()
                    .map_err(|e| log::info!("{}: icon not fetched: {e:#}", app.name))
                    .ok()
                    .flatten()
            } else {
                None
            };
            post(move |a| a.checked(&app, results, icon));
        });
    }

    fn checked(
        &mut self,
        app: &LibApp,
        results: Vec<(Deployment, Result<Remote, String>)>,
        icon: Option<forge::Icon>,
    ) {
        self.checking = self.checking.saturating_sub(1);
        // Removed, or edited (and so checked again) meanwhile: these answers
        // are to an older question.
        let now = self.library.app(&app.id).filter(|now| now.source == app.source).cloned();
        let Some(now) = now else {
            self.refresh_summary();
            return;
        };
        if let Some(icon) = icon {
            self.follow_icon(&app.id, icon);
        }
        for (d, r) in results {
            let same = |x: &&Deployment| x.id == d.id && x.channel == d.channel && x.pattern == d.pattern;
            if !now.deployments.iter().any(|x| same(&x)) {
                continue;
            }
            let st = self.status.entry((app.id.clone(), d.id)).or_default();
            st.checking = false;
            match r {
                Ok(remote) => {
                    st.remote = Some(remote);
                    st.error = None;
                }
                Err(e) => {
                    st.remote = None;
                    st.error = Some(e);
                }
            }
        }
        // Checked afresh: a watch starts over.
        self.watches.remove(&app.id);
        self.watch(&app.id);
        self.refresh_app(&app.id);
        self.refresh_summary();
    }

    /// Looks at an app again in a minute while a build of it is in progress,
    /// and stops once none is. Only with a token: without one, GitHub's
    /// hourly allowance would soon be spent (and Actions builds can't be
    /// downloaded anyway).
    fn watch(&mut self, id: &str) {
        let awaited = self
            .library
            .app(id)
            .is_some_and(|app| app.deployments.iter().any(|d| self.awaits_build(id, &d.id)));
        let over = self
            .watches
            .get(id)
            .is_some_and(|w| w.since.elapsed() >= WATCH_FOR || w.failures >= WATCH_FAILURES);
        if !awaited || over || self.token.is_none() {
            self.watches.remove(id);
            return;
        }
        self.watch_serial += 1;
        let serial = self.watch_serial;
        self.watches
            .entry(id.to_string())
            .or_insert_with(|| Watch { since: Instant::now(), serial, failures: 0 })
            .serial = serial;
        let id = id.to_string();
        slint::Timer::single_shot(WATCH_EVERY, move || {
            with_app(Box::new(move |a: &mut App| {
                if a.watches.get(&id).is_some_and(|w| w.serial == serial) {
                    a.look_again(&id);
                }
            }));
        });
    }

    fn awaits_build(&self, app: &str, dep: &str) -> bool {
        self.status
            .get(&(app.to_string(), dep.to_string()))
            .is_some_and(DepState::awaits_build)
    }

    /// Checks a watched app's awaited deployments, quietly: the list only
    /// changes if what they offer did.
    fn look_again(&mut self, id: &str) {
        let Some(app) = self.library.app(id).cloned() else {
            self.watches.remove(id);
            return;
        };
        let deps: Vec<Deployment> =
            app.deployments.iter().filter(|d| self.awaits_build(id, &d.id)).cloned().collect();
        if deps.is_empty() || self.token.is_none() {
            self.watches.remove(id);
            self.refresh_app(id);
            return;
        }
        let token = self.token.clone();
        std::thread::spawn(move || {
            let forge = forge::forge(&app.source, token);
            let results: Vec<_> = deps
                .into_iter()
                .map(|d| {
                    let r = forge.resolve(&d.channel, &d.pattern).map_err(|e| short(&e));
                    (d, r)
                })
                .collect();
            post(move |a| a.looked_again(&app, results));
        });
    }

    fn looked_again(&mut self, app: &LibApp, results: Vec<(Deployment, Result<Remote, String>)>) {
        let Some(now) = self.library.app(&app.id).cloned() else { return };
        // Checked in full or edited meanwhile: that check has the say.
        if now.source != app.source || !self.watches.contains_key(&app.id) {
            return;
        }
        let mut new = Vec::new();
        let mut failed = None;
        for (d, r) in results {
            let Some(dep) = now.deployments.iter().find(|x| x.id == d.id) else { continue };
            if dep.channel != d.channel || dep.pattern != d.pattern {
                continue;
            }
            let st = self.status.entry((app.id.clone(), d.id.clone())).or_default();
            match r {
                Ok(remote) => {
                    if st.error.as_deref().is_some_and(forge::awaits_build) {
                        st.error = None;
                    }
                    if st.remote.as_ref().map(|r| &r.key) != Some(&remote.key)
                        && dep.installed.as_ref().map(|i| &i.key) != Some(&remote.key)
                    {
                        new.push(remote.version.clone());
                    }
                    st.remote = Some(remote);
                }
                Err(e) if forge::awaits_build(&e) => {
                    st.remote = None;
                    st.error = Some(e);
                }
                Err(e) => failed = Some((d.id, e)),
            }
        }
        if let Some(w) = self.watches.get_mut(&app.id) {
            w.failures = if failed.is_some() { w.failures + 1 } else { 0 };
            // What is known stands until it gives up.
            if let (Some((dep, e)), true) = (failed, w.failures >= WATCH_FAILURES) {
                log::info!("{}: no longer looking for the build in progress: {e}", app.name);
                self.status.entry((app.id.clone(), dep)).or_default().error = Some(e);
            }
        }
        self.watch(&app.id);
        self.refresh_app(&app.id);
        if !new.is_empty() {
            self.toast(&format!("{}: new build {} is ready", now.name, new.join(", ")), false);
        }
    }

    /// Puts a freshly fetched repository icon in place for an app that
    /// follows the repository's, when it differs from the one it has.
    fn follow_icon(&mut self, id: &str, icon: forge::Icon) {
        let Some(app) = self.library.app_mut(id) else { return };
        if crate::ops::follow_icon(app, icon) {
            self.icons.remove(id);
            self.save_library();
        }
    }

    // ------------------------------------------------------------ updating

    fn update_all(&mut self) {
        let targets = self.updatable_targets();
        if targets.is_empty() {
            self.toast("Nothing to update: check for updates first", false);
            return;
        }
        self.prepare(targets, false);
    }

    fn update_app(&mut self, i: usize, force: bool) {
        let Some(app) = self.library.apps.get(i) else {
            return;
        };
        let all = self.updatable_targets();
        let targets: Vec<(String, String)> = if force {
            // The additional downloads have a Download again of their own.
            app.deployments.iter().filter(|d| !app.is_extra(d)).map(|d| (app.id.clone(), d.id.clone())).collect()
        } else {
            let mine: Vec<_> = all.into_iter().filter(|(a, _)| *a == app.id).collect();
            if mine.is_empty() {
                // Not checked yet: whatever is not installed.
                app.deployments
                    .iter()
                    .filter(|d| d.installed.is_none())
                    .map(|d| (app.id.clone(), d.id.clone()))
                    .collect()
            } else {
                mine
            }
        };
        if targets.is_empty() {
            self.toast(&format!("{} is up to date", app.name), false);
            return;
        }
        self.prepare(targets, force);
    }

    /// Downloads, checks and unpacks the builds for `targets`, then shows the
    /// plan (or asks what only the user can decide first).
    fn prepare(&mut self, targets: Vec<(String, String)>, force: bool) {
        if self.occupied() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.busy = Some(cancel.clone());
        self.set_busy_text("Preparing…");
        let mut jobs = Vec::new();
        for (app_id, dep_id) in &targets {
            let Some(app) = self.library.app(app_id) else { continue };
            let Some(dep) = app.deployments.iter().find(|d| d.id == *dep_id) else {
                continue;
            };
            let st = self.status.entry((app_id.clone(), dep_id.clone())).or_default();
            st.working = Some("waiting…".into());
            st.error = None;
            jobs.push((app.clone(), dep.clone(), st.remote.clone()));
        }
        for (app_id, _) in &targets {
            self.refresh_app(app_id);
        }
        self.refresh_summary();
        let token = self.token.clone();
        let dirs = self.settings.dirs.clone();
        let library = self.library.clone();
        let threads = if self.settings.parallel_downloads { crate::ops::PARALLEL_DOWNLOADS } else { 1 };
        std::thread::spawn(move || {
            let results = crate::ops::run_jobs(jobs, threads, |(app, dep, remote)| {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                let (app_id, dep_id) = (app.id.clone(), dep.id.clone());
                let set_working = |text: String, progress: Option<f32>| {
                    let (a_id, d_id) = (app_id.clone(), dep_id.clone());
                    post(move |a| {
                        let st = a.status.entry((a_id.clone(), d_id)).or_default();
                        st.working = Some(text.clone());
                        st.progress = progress;
                        a.set_busy_text(&text);
                        a.refresh_app(&a_id);
                    });
                };
                let forge = forge::forge(&app.source, token.clone());
                let ctx = PlanContext {
                    dirs: &dirs,
                    library: &library,
                };
                let mut last = Instant::now() - Duration::from_secs(1);
                let name = app.name.clone();
                let result = crate::ops::prepare(
                    forge.as_ref(),
                    &ctx,
                    &app,
                    &dep,
                    remote,
                    force,
                    &cancel,
                    &mut |step| match step {
                        Step::Checking => set_working(format!("{name}: checking…"), None),
                        Step::Downloading(done, total) => {
                            if last.elapsed() < Duration::from_millis(120) && done != total {
                                return;
                            }
                            last = Instant::now();
                            let frac = done as f32 / total as f32;
                            set_working(
                                format!("{name}: downloading {}%", (frac * 100.0).round().min(100.0)),
                                Some(frac),
                            );
                        }
                        Step::LookingInside => set_working(format!("{name}: looking inside…"), None),
                    },
                );
                Some((app_id, dep_id, result))
            });
            let mut ready = Vec::new();
            let mut picks = Vec::new();
            let mut failed = Vec::new();
            for (app_id, dep_id, result) in results.into_iter().flatten() {
                match result {
                    Ok(Prep::Ready(t)) => ready.push(*t),
                    Ok(Prep::NeedPick(p)) => picks.push(p),
                    Ok(Prep::UpToDate) => {}
                    Err(e) => failed.push((app_id, dep_id, chain(&e))),
                }
            }
            let cancelled = cancel.load(Ordering::Relaxed);
            post(move |a| a.prepared(targets, force, ready, picks, failed, cancelled));
        });
    }

    fn prepared(
        &mut self,
        targets: Vec<(String, String)>,
        force: bool,
        ready: Vec<Task>,
        picks: Vec<Pick>,
        failed: Vec<(String, String, String)>,
        cancelled: bool,
    ) {
        self.busy = None;
        for (a, d) in &targets {
            if let Some(st) = self.status.get_mut(&(a.clone(), d.clone())) {
                st.working = None;
                st.progress = None;
            }
        }
        if !cancelled {
            for (a, d, e) in &failed {
                let st = self.status.entry((a.clone(), d.clone())).or_default();
                st.error = Some(e.lines().next().unwrap_or("").to_string());
            }
        }
        // What was fetched is the newest known, even if a check found
        // another before.
        for t in &ready {
            let st = self.status.entry((t.app_id.clone(), t.dep_id.clone())).or_default();
            st.remote = t.remote.clone().or(st.remote.take());
        }
        self.refresh_rows();
        if cancelled {
            for t in &ready {
                plan::discard_staging(t);
            }
            self.toast("Stopped", false);
            return;
        }
        if !failed.is_empty() {
            let names: Vec<String> = failed
                .iter()
                .map(|(a, _, e)| {
                    let name = self.library.app(a).map(|x| x.name.clone()).unwrap_or_default();
                    format!("{name}: {e}")
                })
                .collect();
            self.toast(&names.join("\n"), true);
        }
        let mut queue: VecDeque<Pick> = picks.into();
        if let Some(current) = queue.pop_front() {
            self.show_picker(PickState {
                checked: vec![false; current.options.len()],
                current,
                queue,
                targets,
                force,
                ready,
            });
            return;
        }
        if ready.is_empty() {
            if failed.is_empty() {
                self.toast("Everything is up to date", false);
            }
            return;
        }
        self.show_plan(Pending {
            tasks: ready,
            remove: None,
        });
    }

    fn show_plan(&mut self, pending: Pending) {
        let ui = self.ui();
        let pv = ui.global::<PlanView>();
        let mut rows = Vec::new();
        let (mut downloads, mut bytes, mut copies, mut deletes, mut warnings) = (0, 0u64, 0, 0, 0);
        for t in &pending.tasks {
            for r in t.rows() {
                match r.tone {
                    1 => downloads += 1,
                    2 | 3 | 5 | 6 => copies += 1,
                    4 => deletes += 1,
                    8 => warnings += 1,
                    _ => {}
                }
                rows.push(PlanRow {
                    tone: r.tone,
                    verb: r.verb.into(),
                    text: r.text.into(),
                    detail: r.detail.into(),
                });
            }
            for a in &t.actions {
                if let plan::Action::Downloaded { size, .. } = a {
                    bytes += size;
                }
            }
        }
        let removal = pending.remove.is_some() || pending.tasks.iter().all(|t| t.removal);
        let mut parts = Vec::new();
        if downloads > 0 {
            parts.push(format!(
                "{downloads} download{} ({}, already fetched to the cache)",
                if downloads == 1 { "" } else { "s" },
                human_size(bytes)
            ));
        }
        if copies > 0 {
            parts.push(format!("{copies} file{} to put in place", if copies == 1 { "" } else { "s" }));
        }
        if deletes > 0 {
            parts.push(format!("{deletes} to delete"));
        }
        if warnings > 0 {
            parts.push(format!("{warnings} warning{}", if warnings == 1 { "" } else { "s" }));
        }
        let summary = format!(
            "{}. Nothing changes until you {}.",
            if parts.is_empty() { "Nothing to do".to_string() } else { parts.join(", ") },
            if removal { "remove" } else { "apply" }
        );
        pv.set_title(
            if let Some(what) = &pending.remove {
                format!("Remove {}", self.removal_name(what))
            } else if removal {
                format!("Remove {}", pending.tasks.first().map(|t| t.app_name.as_str()).unwrap_or(""))
            } else if pending.tasks.len() == 1 {
                format!("Update {}", pending.tasks[0].app_name)
            } else {
                format!("Update {} deployments", pending.tasks.len())
            }
            .into(),
        );
        pv.set_summary(summary.into());
        pv.set_rows(ModelRc::new(VecModel::from(rows)));
        pv.set_danger(removal);
        pv.set_apply_text(if removal { "Remove" } else { "Apply" }.into());
        pv.set_can_apply(!(removal && deletes == 0 && pending.remove.is_none()));
        pv.set_applying(false);
        pv.set_shown(true);
        self.pending = Some(pending);
    }

    fn cancel_plan(&mut self) {
        if let Some(p) = self.pending.take() {
            for t in &p.tasks {
                plan::discard_staging(t);
            }
        }
        self.ui().global::<PlanView>().set_shown(false);
    }

    fn apply_plan(&mut self) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        if self.busy.is_some() {
            return;
        }
        let mut tasks = pending.tasks.clone();
        // Yoink itself last, once everything else is in place.
        tasks.sort_by_key(|t| self.library.app(&t.app_id).is_some_and(|a| a.is_yoink()));
        let cancel = Arc::new(AtomicBool::new(false));
        self.busy = Some(cancel);
        self.ui().global::<PlanView>().set_applying(true);
        self.set_busy_text("Installing…");
        self.refresh_summary();
        let stops = crate::ops::stop_dirs(&self.settings.dirs);
        for t in &tasks {
            let st = self.status.entry((t.app_id.clone(), t.dep_id.clone())).or_default();
            st.working = Some(if t.removal { "removing…" } else { "installing…" }.into());
        }
        self.refresh_rows();
        let done: Arc<Mutex<Option<Applied>>> = Arc::default();
        let results = done.clone();
        let thread = std::thread::spawn(move || {
            let mut results = Vec::new();
            for t in tasks {
                let (placed, r) = plan::apply(&t, &stops);
                if r.is_ok() {
                    plan::discard_staging(&t);
                }
                results.push((t, placed, r.map_err(|e| chain(&e))));
            }
            // Tell the desktop about new or removed entries and file types.
            crate::filetypes::Refresh::of(results.iter().flat_map(|(t, _, _)| t.touched())).run();
            if let Ok(mut done) = done.lock() {
                *done = Some(results);
            }
            post(|a| a.finish_applying());
        });
        self.applying = Some(Applying { thread, results });
    }

    /// Records what the plan being applied did, waiting for it if needed.
    fn finish_applying(&mut self) {
        let Some(a) = self.applying.take() else { return };
        let _ = a.thread.join();
        let results = a.results.lock().ok().and_then(|mut r| r.take()).unwrap_or_default();
        self.applied(results);
    }

    fn applied(&mut self, results: Applied) {
        self.busy = None;
        let pending = self.pending.take();
        let ui = self.ui();
        ui.global::<PlanView>().set_shown(false);
        ui.global::<PlanView>().set_applying(false);
        let mut ok = 0;
        let mut errors = Vec::new();
        let mut yoink_updated = None;
        for (t, placed, r) in results {
            let key = (t.app_id.clone(), t.dep_id.clone());
            if let Some(st) = self.status.get_mut(&key) {
                st.working = None;
                st.progress = None;
            }
            let Some(name) = self.library.app(&t.app_id).map(|a| a.name.clone()) else { continue };
            let rec = crate::ops::record(&mut self.library, &t, placed, &r);
            if rec.icon_changed {
                self.icons.remove(&t.app_id);
            }
            if let Some(exe) = rec.yoink_exe {
                self.restart_into = Some(exe);
                yoink_updated = Some(t.to.clone());
            }
            match r {
                Ok(()) => {
                    ok += u32::from(rec.ok);
                    if let Some(st) = self.status.get_mut(&key) {
                        st.error = None;
                    }
                }
                Err(e) => {
                    if !t.removal {
                        if let Some(st) = self.status.get_mut(&key) {
                            st.error = Some(e.lines().next().unwrap_or("").to_string());
                        }
                    }
                    log::error!("{name}: {e}");
                    errors.push(format!("{name}: {e}"));
                }
            }
        }
        let mut removed = None;
        if let Some(what) = pending.and_then(|p| p.remove) {
            if errors.is_empty() {
                removed = Some(self.removal_name(&what));
                self.drop_removed(&what);
            }
        }
        self.save_library();
        self.refresh_rows();
        self.sync_prefs();
        if let Some(name) = removed {
            self.toast(&format!("Removed {name} and its files"), false);
        } else if let (Some(v), true) = (&yoink_updated, errors.is_empty()) {
            self.toast(&format!("Yoink {v} is installed: restart Yoink to use it"), false);
        } else if errors.is_empty() {
            self.toast(&format!("Done: {ok} item{}", if ok == 1 { "" } else { "s" }), false);
        } else {
            self.toast(&errors.join("\n"), true);
        }
    }

    // ------------------------------------------------------------- picking

    fn show_picker(&mut self, state: PickState) {
        let ui = self.ui();
        let pk = ui.global::<Picker>();
        let app = self.library.app(&state.current.app_id).map(|a| a.name.clone()).unwrap_or_default();
        pk.set_title(state.current.title.clone().into());
        pk.set_detail(format!("{}  ({app}, {})", state.current.detail, state.current.version).into());
        pk.set_multi(state.current.multi);
        self.picking = Some(state);
        self.sync_picker();
        pk.set_shown(true);
    }

    fn sync_picker(&self) {
        let Some(s) = &self.picking else { return };
        let opts: Vec<PickOpt> = s
            .current
            .options
            .iter()
            .zip(&s.checked)
            .map(|(o, c)| PickOpt {
                text: o.clone().into(),
                checked: *c,
            })
            .collect();
        self.ui().global::<Picker>().set_options(ModelRc::new(VecModel::from(opts)));
    }

    fn picker_toggle(&mut self, i: usize) {
        let Some(s) = &mut self.picking else { return };
        if i >= s.checked.len() {
            return;
        }
        if s.current.multi {
            s.checked[i] = !s.checked[i];
        } else {
            for (j, c) in s.checked.iter_mut().enumerate() {
                *c = j == i;
            }
        }
        self.sync_picker();
    }

    fn picker_confirm(&mut self) {
        let Some(s) = self.picking.take() else { return };
        let chosen: Vec<&String> = s
            .current
            .options
            .iter()
            .zip(&s.checked)
            .filter(|(_, c)| **c)
            .map(|(o, _)| o)
            .collect();
        if chosen.is_empty() && !s.current.multi {
            self.picking = Some(s);
            self.toast("Pick one first", false);
            return;
        }
        let chosen: Vec<&str> = chosen.iter().map(|o| o.as_str()).collect();
        crate::ops::apply_pick(&mut self.library, &s.current, &chosen);
        self.save_library();
        self.ui().global::<Picker>().set_shown(false);
        // Prepare again: what is downloaded already is still in the cache.
        self.prepare(s.targets, s.force);
    }

    fn picker_cancel(&mut self) {
        let Some(s) = self.picking.take() else { return };
        self.ui().global::<Picker>().set_shown(false);
        let mut s = s;
        // Not asked about again when a later question is answered.
        s.targets.retain(|(a, d)| *a != s.current.app_id || *d != s.current.dep_id);
        if let Some(next) = s.queue.pop_front() {
            s.checked = vec![false; next.options.len()];
            s.current = next;
            self.show_picker(s);
            return;
        }
        if !s.ready.is_empty() {
            self.show_plan(Pending {
                tasks: s.ready,
                remove: None,
            });
        }
    }

    // ------------------------------------------------------------ removing

    /// Asks about removing an app, or one additional download of it.
    fn ask_remove(&mut self, i: usize, dep: Option<String>) {
        if self.occupied() {
            return;
        }
        let Some(app) = self.library.apps.get(i) else { return };
        let files: usize = app
            .deployments
            .iter()
            .filter(|d| dep.as_ref().is_none_or(|id| d.id == *id))
            .filter_map(|d| d.installed.as_ref())
            .map(|inst| inst.files.len())
            .sum();
        let ui = self.ui();
        let c = ui.global::<Confirm>();
        c.set_title(
            if dep.is_some() {
                format!("Remove {}'s additional download?", app.name)
            } else {
                format!("Remove {}?", app.name)
            }
            .into(),
        );
        c.set_text(
            if files > 0 {
                format!(
                    "Yoink put {files} file{} in place for it. Delete them (you see the list first), or stop managing it and leave them where they are.",
                    if files == 1 { "" } else { "s" }
                )
            } else {
                "Nothing of it is installed.".to_string()
            }
            .into(),
        );
        c.set_has_files(files > 0);
        c.set_shown(true);
        self.confirm = Some(Removal { app: app.id.clone(), dep });
    }

    fn remove_files(&mut self) {
        if self.occupied() {
            return;
        }
        let Some(what) = self.confirm.take() else { return };
        self.ui().global::<Confirm>().set_shown(false);
        let Some(app) = self.library.app(&what.app) else { return };
        let task = plan::removal(&self.library, app, what.dep.as_deref());
        self.show_plan(Pending {
            tasks: vec![task],
            remove: Some(what),
        });
    }

    fn forget_app(&mut self) {
        if self.occupied() {
            return;
        }
        let Some(what) = self.confirm.take() else { return };
        self.ui().global::<Confirm>().set_shown(false);
        let name = self.removal_name(&what);
        self.drop_removed(&what);
        self.save_library();
        self.refresh_rows();
        self.toast(&format!("{name} is no longer managed; its files stay"), false);
    }

    fn removal_name(&self, what: &Removal) -> String {
        let name = self.library.app(&what.app).map(|a| a.name.clone()).unwrap_or_default();
        if what.dep.is_some() {
            format!("{name}'s additional download")
        } else {
            name
        }
    }

    fn drop_removed(&mut self, what: &Removal) {
        let Some(dep) = &what.dep else { return self.drop_app(&what.app) };
        if let Some(app) = self.library.app_mut(&what.app) {
            app.deployments.retain(|d| d.id != *dep);
            app.settle_extras();
        }
        self.status.remove(&(what.app.clone(), dep.clone()));
    }

    fn drop_app(&mut self, id: &str) {
        crate::ops::drop_app(&mut self.library, id);
        self.status.retain(|(a, _), _| a != id);
        self.watches.remove(id);
        self.icons.remove(id);
    }

    // -------------------------------------------------------------- editor

    /// Opens the editor, unless something is under way: says whether it did.
    fn open_editor(&mut self, index: Option<usize>) -> bool {
        if self.waiting {
            self.occupied();
            return false;
        }
        if self.busy.is_some() && index.is_some() {
            self.toast("Wait for the current work to finish before editing", false);
            return false;
        }
        let ui = self.ui();
        let e = ui.global::<Editor>();
        self.editor_serial += 1;
        let state = match index.and_then(|i| self.library.apps.get(i)) {
            Some(app) => EditorState::new(self.editor_serial, app.clone(), true),
            None => EditorState::new(
                self.editor_serial,
                LibApp {
                    id: String::new(),
                    name: String::new(),
                    source: Source::Github {
                        owner: String::new(),
                        repo: String::new(),
                    },
                    icon: None,
                    icon_source: IconSource::None,
                    // Follow the repository's icon unless one is picked by hand.
                    icon_auto: true,
                    description: String::new(),
                    group: String::new(),
                    deployments: Vec::new(),
                },
                false,
            ),
        };
        e.set_editing(state.editing);
        e.set_repo(if state.editing { state.app.source.label().into() } else { "".into() });
        e.set_status("".into());
        e.set_status_error(false);
        e.set_busy(false);
        e.set_fetched(state.editing);
        e.set_name(state.app.name.clone().into());
        e.set_icon_auto(state.app.icon_auto);
        e.set_icon_loading(false);
        e.set_icon_url("".into());
        e.set_group(state.app.group.clone().into());
        let groups: Vec<SharedString> = self.library.groups().into_iter().map(Into::into).collect();
        e.set_groups(ModelRc::new(VecModel::from(groups)));
        e.set_workflows(ModelRc::default());
        e.set_default_branch("".into());
        self.editor = Some(state);
        self.editor_show_icon();
        self.editor_show_deps();
        self.editor_show_dep();
        e.set_shown(true);
        if index.is_some() {
            // Workflows, default branch, offers.
            self.editor_fetch();
        }
        true
    }

    fn close_editor(&mut self) {
        self.editor = None;
        let ui = self.ui();
        ui.global::<Editor>().set_shown(false);
        ui.invoke_focus_main();
    }

    fn editor_show_icon(&mut self) {
        let Some(ed) = &self.editor else { return };
        let ui = self.ui();
        let e = ui.global::<Editor>();
        let img = match &ed.icon {
            Some((bytes, ext, _)) => {
                if ext == "svg" {
                    Image::load_from_svg_data(bytes).ok()
                } else {
                    let dir = config::cache_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    let p = dir.join(format!("editor-icon.{ext}"));
                    std::fs::write(&p, bytes).ok().and_then(|_| Image::load_from_path(&p).ok())
                }
            }
            None => ed.app.icon_path().and_then(|p| Image::load_from_path(&p).ok()),
        };
        let img = img.map(|i| crate::icons::smooth(i, self.icon_px()));
        let source = ed.icon.as_ref().map(|(_, _, s)| *s).unwrap_or(ed.app.icon_source);
        e.set_icon_from(
            match (img.is_some(), source) {
                (false, _) | (true, IconSource::None) => "No icon yet",
                (true, IconSource::Avatar) => "The owner's avatar (the repository has no icon Yoink recognised)",
                (true, IconSource::Repo) => "From the repository",
                (true, IconSource::AppImage) => "From inside the AppImage",
                (true, IconSource::Custom) => "Your own image",
            }
            .into(),
        );
        e.set_has_icon(img.is_some());
        e.set_icon(img.unwrap_or_default());
        let name = e.get_name();
        e.set_letter(
            name.chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "?".into())
                .into(),
        );
    }

    fn editor_fetch(&mut self) {
        let ui = self.ui();
        let e = ui.global::<Editor>();
        let Some(ed) = &mut self.editor else { return };
        let typed = e.get_repo();
        let source = if ed.editing && typed.as_str() == ed.app.source.label() {
            ed.app.source.clone()
        } else {
            match Source::parse(&typed) {
                Some(s) => s,
                None => {
                    e.set_status("That is not a GitHub repository: type owner/name or paste its URL".into());
                    e.set_status_error(true);
                    return;
                }
            }
        };
        if !ed.editing || source != ed.app.source {
            e.set_status(format!("Looking up {}…", source.label()).into());
            e.set_status_error(false);
        }
        e.set_busy(true);
        ed.fetch_serial += 1;
        let (id, serial) = (ed.id, ed.fetch_serial);
        let editing = ed.editing;
        let token = self.token.clone();
        std::thread::spawn(move || {
            let f = forge::forge(&source, token);
            let info = f.info();
            let icon = if editing { Ok(None) } else { info.as_ref().ok().map(|_| f.icon()).unwrap_or(Ok(None)) };
            let offers: Vec<(Channel, Result<Offer, String>)> = if info.is_ok() && !editing {
                crate::ops::first_offers(f.as_ref())
                    .into_iter()
                    .map(|(c, r)| (c, r.map_err(|e| short(&e))))
                    .collect()
            } else {
                Vec::new()
            };
            let info = info.map_err(|e| short(&e));
            let icon = icon.ok().flatten();
            post(move |a| a.editor_fetched((id, serial), source, info, icon, offers));
        });
    }

    fn editor_fetched(
        &mut self,
        asked: (u64, u64),
        source: Source,
        info: Result<RepoInfo, String>,
        icon: Option<forge::Icon>,
        offers: Vec<(Channel, Result<Offer, String>)>,
    ) {
        let ui = self.ui();
        let e = ui.global::<Editor>();
        let Some(ed) = &mut self.editor else { return };
        if (ed.id, ed.fetch_serial) != asked {
            return;
        }
        e.set_busy(false);
        let info = match info {
            Ok(i) => i,
            Err(err) => {
                e.set_status(format!("Could not look up {}: {err}", source.label()).into());
                e.set_status_error(true);
                return;
            }
        };
        // What was typed while it was looked up stays.
        self.editor_commit();
        let Some(ed) = &mut self.editor else { return };
        let other = ed.app.source != source;
        if other {
            // Another repository than the one shown: nothing known of that
            // one holds.
            ed.offers.clear();
            ed.loading.clear();
            ed.icon_serial += 1;
            e.set_icon_loading(false);
        }
        for (c, o) in &offers {
            ed.offers.insert(channel_key(c), o.clone());
        }
        if ed.editing {
            if other {
                e.set_status(format!("Its builds will come from {} once saved", source.label()).into());
                e.set_status_error(false);
                ed.app.source = source;
                ed.app.description = info.description.clone();
            }
        } else {
            if other {
                ed.app.source = source;
                ed.app.name = info.name.clone();
                ed.app.deployments.clear();
                ed.selected = 0;
                ed.icon = None;
                e.set_name(info.name.clone().into());
            }
            ed.app.description = info.description.clone();
            if let Some(icon) = icon {
                ed.icon = Some((icon.bytes, icon.ext.to_string(), icon.source));
            }
            if ed.app.deployments.is_empty() {
                // The first deployment: Releases if it has files, else Actions.
                let channel = offers
                    .iter()
                    .find(|(_, o)| o.as_ref().map(|o| !o.files.is_empty()).unwrap_or(false))
                    .map(|(c, _)| c.clone())
                    .unwrap_or(Channel::Releases { prerelease: false });
                ed.app.deployments.push(Deployment::new(
                    "1".into(),
                    channel,
                    Kind::Binary,
                    String::new(),
                ));
                ed.selected = 0;
            }
            let none = offers.iter().all(|(_, o)| o.as_ref().map(|o| o.files.is_empty()).unwrap_or(true));
            let mut found = format!("Found {}", info.name);
            if !info.description.is_empty() {
                found += &format!(": {}", info.description);
            }
            if none {
                found += ". It offers no files in Releases or recent Actions runs yet.";
            }
            if let Some(existing) = self.library.apps.iter().find(|a| a.source.same(&ed.app.source)) {
                found += &format!(
                    "\nIt is already in the list as {}: add another deployment to it by editing it, or carry on to add it twice.",
                    existing.name
                );
            }
            e.set_status(found.into());
            e.set_status_error(false);
        }
        e.set_default_branch(info.default_branch.clone().into());
        ed.info = Some(info);
        e.set_fetched(true);
        self.editor_show_icon();
        self.editor_show_deps();
        self.editor_show_dep();
        self.editor_load_offer();
    }

    fn editor_show_deps(&self) {
        let Some(ed) = &self.editor else { return };
        let rows: Vec<EdDep> = ed
            .app
            .deployments
            .iter()
            .map(|d| EdDep {
                label: d.label().into(),
                detail: if d.pattern.is_empty() { "no file picked".to_string() } else { d.pattern.clone() }.into(),
                extra: ed.app.is_extra(d),
            })
            .collect();
        let ui = self.ui();
        let e = ui.global::<Editor>();
        e.set_deps(ModelRc::new(VecModel::from(rows)));
        e.set_selected(ed.selected as i32);
    }

    /// The selected deployment into the form.
    fn editor_show_dep(&mut self) {
        let ui = self.ui();
        let e = ui.global::<Editor>();
        let Some(ed) = &mut self.editor else { return };
        let workflows = ed.all_workflows();
        if workflows != ed.workflows {
            let shown: Vec<SharedString> = workflows.iter().map(|w| w.into()).collect();
            e.set_workflows(ModelRc::new(VecModel::from(shown)));
            ed.workflows = workflows;
        }
        let ed = &*ed;
        let Some(d) = ed.app.deployments.get(ed.selected) else {
            e.set_cands(ModelRc::default());
            return;
        };
        match &d.channel {
            Channel::Releases { prerelease } => {
                e.set_channel(0);
                e.set_prerelease(*prerelease);
            }
            Channel::Actions { workflow, branch } => {
                e.set_channel(1);
                let idx = ed.workflows.iter().position(|w| w == workflow).map_or(-1, |i| i as i32);
                e.set_workflow(idx);
                e.set_branch(branch.clone().into());
            }
        }
        e.set_pattern(d.pattern.clone().into());
        e.set_kind(d.kind.index() as i32);
        e.set_desktop(d.desktop);
        e.set_extra(d.extra);
        e.set_can_extra(ed.app.deployments.iter().any(|x| x.id != d.id && !x.extra));
        e.set_install_name(d.install_name.clone().into());
        e.set_vst2(d.formats.vst2);
        e.set_vst3(d.formats.vst3);
        e.set_lv2(d.formats.lv2);
        e.set_clap(d.formats.clap);
        let mut inner = Vec::new();
        if !d.inner.is_empty() {
            inner.push(d.inner.clone());
        }
        if !d.vst2.is_empty() {
            inner.push(format!("VST2: {}", d.vst2.join(", ")));
        }
        e.set_inner(inner.join("; ").into());
        self.editor_show_offer();
    }

    fn editor_show_offer(&self) {
        let Some(ed) = &self.editor else { return };
        let ui = self.ui();
        let e = ui.global::<Editor>();
        let Some(d) = ed.app.deployments.get(ed.selected) else { return };
        match ed.offers.get(&channel_key(&d.channel)) {
            None => {
                e.set_offer_loading(true);
                e.set_cands(ModelRc::default());
                e.set_offer_version("".into());
                e.set_offer_note("".into());
                e.set_offer_note_stands_out(false);
                e.set_cand(-1);
            }
            Some(Err(err)) => {
                e.set_offer_loading(false);
                e.set_cands(ModelRc::default());
                e.set_offer_version("".into());
                e.set_offer_note(err.clone().into());
                e.set_offer_note_stands_out(false);
                e.set_cand(-1);
            }
            Some(Ok(o)) => {
                e.set_offer_loading(false);
                let cands: Vec<Cand> = o
                    .files
                    .iter()
                    .map(|f| Cand {
                        name: f.name.clone().into(),
                        size: human_size(f.size).into(),
                        kind: detect::guess_kind(&f.name).label().into(),
                        unlikely: detect::suitability(&f.name).is_none_or(|s| s < 0),
                    })
                    .collect();
                e.set_cands(ModelRc::new(VecModel::from(cands)));
                e.set_offer_version(o.version.clone().into());
                e.set_offer_note(o.note.clone().into());
                e.set_offer_note_stands_out(crate::forge::note_stands_out(&o.note));
                // The one that would be used.
                let sel = pattern::best_match(&d.pattern, o.files.iter().enumerate(), |(_, f)| &f.name);
                e.set_cand(sel.map_or(-1, |(i, _)| i as i32));
            }
        }
    }

    /// The form into the selected deployment.
    fn editor_commit(&mut self) {
        let ui = self.ui();
        let e = ui.global::<Editor>();
        let Some(ed) = &mut self.editor else { return };
        ed.app.name = e.get_name().trim().to_string();
        ed.app.group = self.library.group_name(&e.get_group());
        let Some(d) = ed.app.deployments.get_mut(ed.selected) else { return };
        d.channel = if e.get_channel() == 1 {
            let w = e.get_workflow();
            Channel::Actions {
                workflow: usize::try_from(w).ok().and_then(|w| ed.workflows.get(w).cloned()).unwrap_or_default(),
                branch: e.get_branch().trim().to_string(),
            }
        } else {
            Channel::Releases {
                prerelease: e.get_prerelease(),
            }
        };
        d.pattern = e.get_pattern().trim().to_string();
        d.kind = Kind::ALL[(e.get_kind().max(0) as usize).min(3)];
        d.desktop = e.get_desktop();
        d.extra = e.get_extra();
        d.install_name = e.get_install_name().trim().to_string();
        d.formats.vst2 = e.get_vst2();
        d.formats.vst3 = e.get_vst3();
        d.formats.lv2 = e.get_lv2();
        d.formats.clap = e.get_clap();
    }

    fn editor_load_offer(&mut self) {
        self.editor_commit();
        let Some(ed) = &mut self.editor else { return };
        let Some(d) = ed.app.deployments.get(ed.selected) else { return };
        let channel = d.channel.clone();
        let key = channel_key(&channel);
        if ed.offers.contains_key(&key) {
            self.editor_auto_pick();
            self.editor_show_deps();
            self.editor_show_dep();
            return;
        }
        let asked = ed.loading.insert(key.clone());
        let source = ed.app.source.clone();
        let id = ed.id;
        let token = self.token.clone();
        self.editor_show_deps();
        self.editor_show_dep();
        if !asked {
            return;
        }
        std::thread::spawn(move || {
            let r = forge::forge(&source, token).offer(&channel).map_err(|e| short(&e));
            post(move |a| {
                let Some(ed) = &mut a.editor else { return };
                // Another app's by now, or another repository's.
                if ed.id != id || ed.app.source != source {
                    return;
                }
                ed.loading.remove(&key);
                ed.offers.insert(key, r);
                // Shows it, or asks for what the form has been set to since.
                a.editor_load_offer();
            });
        });
    }

    /// A fresh deployment (no file yet) takes the most likely file offered,
    /// one no other deployment of the app uses.
    fn editor_auto_pick(&mut self) {
        let Some(ed) = &mut self.editor else { return };
        let Some(d) = ed.app.deployments.get(ed.selected) else { return };
        if !d.pattern.is_empty() {
            return;
        }
        let Some(Ok(o)) = ed.offers.get(&channel_key(&d.channel)) else { return };
        let taken: Vec<String> = ed
            .app
            .deployments
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != ed.selected)
            .map(|(_, d)| d.pattern.clone())
            .collect();
        let pick = if d.extra { crate::ops::auto_pick_extra } else { crate::ops::auto_pick };
        let Some(i) = pick(o, &taken) else { return };
        self.editor_pick_inner(i);
    }

    fn editor_pick(&mut self, i: usize) {
        self.editor_commit();
        self.editor_pick_inner(i);
        self.editor_show_deps();
        self.editor_show_dep();
    }

    fn editor_pick_inner(&mut self, i: usize) {
        let Some(ed) = &mut self.editor else { return };
        let Some(d) = ed.app.deployments.get(ed.selected) else { return };
        let Some(Ok(o)) = ed.offers.get(&channel_key(&d.channel)) else { return };
        let Some(f) = o.files.get(i) else { return };
        let pat = crate::ops::pattern_for(o, &d.channel, &f.name);
        let kind = detect::guess_kind(&f.name);
        crate::ops::set_file(&mut ed.app.deployments[ed.selected], pat, kind);
    }

    fn editor_set_kind(&mut self, k: usize) {
        self.editor_commit();
        let Some(ed) = &mut self.editor else { return };
        let Some(d) = ed.app.deployments.get_mut(ed.selected) else { return };
        crate::ops::set_kind(d, Kind::ALL[k.min(3)]);
        self.editor_show_deps();
        self.editor_show_dep();
    }

    fn editor_select(&mut self, i: usize) {
        self.editor_commit();
        if let Some(ed) = &mut self.editor {
            if i < ed.app.deployments.len() {
                ed.selected = i;
            }
        }
        self.editor_show_deps();
        self.editor_show_dep();
        self.editor_load_offer();
    }

    fn editor_set_extra(&mut self, v: bool) {
        self.ui().global::<Editor>().set_extra(v);
        self.editor_commit();
        self.editor_show_deps();
        self.editor_show_dep();
    }

    /// Adds a deployment, or an additional download.
    fn editor_add_dep(&mut self, extra: bool) {
        self.editor_commit();
        let Some(ed) = &mut self.editor else { return };
        let channel = ed
            .app
            .deployments
            .get(ed.selected)
            .map(|d| d.channel.clone())
            .unwrap_or(Channel::Releases { prerelease: false });
        let id = ed.app.next_deployment_id();
        let kind = if extra { Kind::Apk } else { Kind::Binary };
        ed.app.deployments.push(Deployment { extra, ..Deployment::new(id, channel, kind, String::new()) });
        ed.selected = ed.app.deployments.len() - 1;
        // The form shows it first: loading its files takes in what the form says.
        self.editor_show_deps();
        self.editor_show_dep();
        self.editor_load_offer();
    }

    fn editor_remove_dep(&mut self, i: usize) {
        self.editor_commit();
        let Some(ed) = &mut self.editor else { return };
        if ed.app.deployments.len() <= 1 || i >= ed.app.deployments.len() {
            return;
        }
        let d = ed.app.deployments.remove(i);
        ed.app.settle_extras();
        if i < ed.selected {
            ed.selected -= 1;
        }
        ed.selected = ed.selected.min(ed.app.deployments.len() - 1);
        if d.installed.is_some() {
            let n = d.installed.as_ref().map(|x| x.files.len()).unwrap_or(0);
            let msg = format!(
                "Its {n} installed file{} stay where they are once saved",
                if n == 1 { "" } else { "s" }
            );
            self.toast(&msg, false);
        }
        self.editor_show_deps();
        self.editor_show_dep();
        self.editor_load_offer();
    }

    fn editor_choose_icon(&mut self) {
        let Some(id) = self.editor.as_ref().map(|ed| ed.id) else { return };
        std::thread::spawn(move || {
            let file = rfd::FileDialog::new()
                .set_title("Pick an icon")
                .add_filter("Images", &["png", "svg", "jpg", "jpeg"])
                .pick_file();
            let Some(file) = file else { return };
            let bytes = std::fs::read(&file).ok();
            post(move |a| {
                // Closed since, or open for another app.
                if a.editor.as_ref().map(|ed| ed.id) != Some(id) {
                    return;
                }
                let Some(bytes) = bytes else {
                    a.toast("Could not read that file", true);
                    return;
                };
                let Some(ext) = forge::image_ext(&bytes) else {
                    a.toast("That is not a PNG, JPEG or SVG image", true);
                    return;
                };
                if let Some(ed) = &mut a.editor {
                    ed.icon = Some((bytes, ext.to_string(), IconSource::Custom));
                    // Never replaced: following the repository makes no sense.
                    ed.icon_serial += 1;
                }
                let ui = a.ui();
                let e = ui.global::<Editor>();
                e.set_icon_auto(false);
                e.set_icon_loading(false);
                a.editor_show_icon();
            });
        });
    }

    /// Fetches the image at the address typed and makes it the app's own icon.
    fn editor_url_icon(&mut self) {
        let ui = self.ui();
        let e = ui.global::<Editor>();
        let url = e.get_icon_url().trim().to_string();
        let Some(ed) = &mut self.editor else { return };
        if url.is_empty() {
            return;
        }
        ed.icon_serial += 1;
        let asked = (ed.id, ed.icon_serial);
        e.set_icon_loading(true);
        std::thread::spawn(move || {
            let icon = forge::fetch_icon(&url).map_err(|e| short(&e));
            post(move |a| {
                let ui = a.ui();
                let e = ui.global::<Editor>();
                let Some(ed) = &mut a.editor else { return };
                if (ed.id, ed.icon_serial) != asked {
                    return;
                }
                e.set_icon_loading(false);
                match icon {
                    Ok((bytes, ext)) => {
                        ed.icon = Some((bytes, ext.to_string(), IconSource::Custom));
                        // Never replaced, as one picked from a file.
                        e.set_icon_auto(false);
                        e.set_icon_url("".into());
                        a.editor_show_icon();
                    }
                    Err(err) => a.toast(&format!("Could not fetch the icon: {err}"), true),
                }
            });
        });
    }

    /// Fetches the repository's icon (or the owner's avatar) again for the
    /// app being edited.
    fn editor_repo_icon(&mut self) {
        let Some(ed) = &mut self.editor else { return };
        let source = ed.app.source.clone();
        ed.icon_serial += 1;
        let asked = (ed.id, ed.icon_serial);
        self.ui().global::<Editor>().set_icon_loading(true);
        let token = self.token.clone();
        std::thread::spawn(move || {
            let icon = forge::forge(&source, token).icon().map_err(|e| short(&e));
            post(move |a| {
                let Some(ed) = &mut a.editor else { return };
                if (ed.id, ed.icon_serial) != asked {
                    return;
                }
                a.ui().global::<Editor>().set_icon_loading(false);
                match icon {
                    Ok(Some(icon)) => {
                        if let Some(ed) = &mut a.editor {
                            ed.icon = Some((icon.bytes, icon.ext.to_string(), icon.source));
                        }
                        a.editor_show_icon();
                    }
                    Ok(None) => a.toast("The repository has no icon, and its owner no avatar", false),
                    Err(e) => a.toast(&format!("Could not fetch the icon: {e}"), true),
                }
            });
        });
    }

    fn editor_save(&mut self) {
        self.editor_commit();
        let Some(ed) = &self.editor else { return };
        let mut app = ed.app.clone();
        if app.name.trim().is_empty() {
            app.name = match &app.source {
                Source::Github { repo, .. } => repo.clone(),
            };
        }
        if let Some(i) = app.deployments.iter().position(|d| d.pattern.is_empty()) {
            if let Some(ed) = &mut self.editor {
                ed.selected = i;
            }
            self.editor_show_deps();
            self.editor_show_dep();
            let ui = self.ui();
            let e = ui.global::<Editor>();
            e.set_status("Pick a file for every deployment (or type a pattern)".into());
            e.set_status_error(true);
            return;
        }
        let editing = ed.editing;
        let icon = ed.icon.clone();
        app.icon_auto = self.ui().global::<Editor>().get_icon_auto();
        if !editing {
            app.id = self.library.new_id(&app.source);
        }
        if let Some((bytes, ext, source)) = icon {
            match crate::ops::save_icon(&app.id, app.icon.as_deref(), &bytes, &ext) {
                Ok(file) => {
                    app.icon = Some(file);
                    app.icon_source = source;
                    self.icons.remove(&app.id);
                }
                Err(e) => log::warn!("could not save the icon: {e:#}"),
            }
        }
        let id = app.id.clone();
        if editing {
            if let Some(slot) = self.library.app_mut(&id) {
                *slot = app;
            }
            // A changed deployment may resolve to another build.
            self.status.retain(|(a, _), _| *a != id);
            self.watches.remove(&id);
        } else {
            self.library.apps.push(app);
        }
        self.save_library();
        self.close_editor();
        self.refresh_rows();
        self.check_app(&id);
    }

    // ------------------------------------------------------------- options

    fn sync_prefs(&self) {
        let ui = self.ui();
        let p = ui.global::<Prefs>();
        let dirs: Vec<DirRow> = DIR_INFO
            .iter()
            .map(|(id, label, detail)| DirRow {
                id: (*id).into(),
                label: (*label).into(),
                path: self.settings.dirs.get(id).into(),
                detail: (*detail).into(),
                placeholder: self.settings.dirs.when_empty(id).into(),
            })
            .collect();
        p.set_dirs(ModelRc::new(VecModel::from(dirs)));
        p.set_has_token(self.token.is_some());
        let warning = self.token_warning.as_ref().filter(|w| {
            !(w.dismissible
                && self.token.as_deref().is_some_and(|t| {
                    !self.settings.token_warning_dismissed.is_empty()
                        && secret::fingerprint(t) == self.settings.token_warning_dismissed
                }))
        });
        p.set_token_warning(warning.map(|w| w.text.clone()).unwrap_or_default().into());
        p.set_token_warning_dismissible(warning.is_some_and(|w| w.dismissible));
        p.set_token_status(
            match (&self.token, self.token_store) {
                (Some(_), Some(s)) => {
                    if self.token_note.is_empty() {
                        format!("A token is saved in {}.", s.label())
                    } else {
                        format!("A token is saved in {}. {}", s.label(), self.token_note)
                    }
                }
                _ => "No token: public repositories and releases only, 60 requests an hour.".into(),
            }
            .into(),
        );
        let names: Vec<SharedString> = ui.global::<Theme>().get_names().iter().collect();
        p.set_theme(
            names
                .iter()
                .position(|n| n.as_str() == self.settings.theme)
                .or_else(|| names.iter().position(|n| n.as_str() == "Iris"))
                .unwrap_or(0) as i32,
        );
        p.set_check_on_startup(self.settings.check_on_startup);
        p.set_parallel_downloads(self.settings.parallel_downloads);
        p.set_hover_opens(self.settings.hover_opens);
        p.set_native_wayland(self.settings.native_wayland);
        p.set_single_instance(self.settings.single_instance);
        p.set_app_subdirs(self.settings.dirs.app_subdirs);
        self.sync_self();
        let plasma = crate::plasma::state(&self.settings.dirs);
        p.set_plasma_on(plasma.present());
        p.set_plasma_enabled(plasma.present() || matches!(plasma, crate::plasma::State::Missing(_)));
        p.set_plasma_status(plasma.describe().into());
        ui.global::<About>().set_config_path(tilde(&config::config_dir().join("settings.toml")).into());
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save() {
            log::warn!("could not save the settings: {e:#}");
            self.toast(&format!("Could not save the options: {e:#}"), true);
        }
    }

    fn set_dir(&mut self, id: &str, path: &str) {
        let path = path.trim().to_string();
        if self.settings.dirs.get(id) == path {
            return;
        }
        if let Err(e) = config::check_dir(&path) {
            self.toast(&e.to_string(), true);
            self.sync_prefs();
            return;
        }
        self.settings.dirs.set(id, path);
        self.save_settings();
        if id == "apps" {
            self.toast("Apps move there when they next update (Force update moves one now)", false);
        }
        if id == "share" {
            match crate::plasma::follow(&self.settings.dirs) {
                Ok(Some(_)) => self.toast("Plasma will look in the new folder from the next login", false),
                Ok(None) => {}
                Err(e) => self.toast(&format!("Could not update the Plasma script: {e:#}"), true),
            }
        }
        self.sync_prefs();
    }

    fn choose_dir(&mut self, id: String) {
        let dirs = &self.settings.dirs;
        let start = if id == "apps" { dirs.apps() } else { dirs.path(&id) }.ok();
        std::thread::spawn(move || {
            let mut d = rfd::FileDialog::new().set_title("Pick a folder");
            if let Some(s) = start.filter(|s| s.is_dir()) {
                d = d.set_directory(s);
            }
            if let Some(dir) = d.pick_folder() {
                let text = tilde(&dir);
                post(move |a| a.set_dir(&id, &text));
            }
        });
    }

    fn save_token(&mut self, t: &str) {
        let t = t.trim().to_string();
        if t.is_empty() {
            return;
        }
        match secret::save(&t) {
            Ok(store) => {
                self.token = Some(t.clone());
                self.token_store = Some(store);
                self.token_note = "Checking it…".into();
                self.token_warning = None;
                self.sync_prefs();
                check_token(t);
            }
            Err(e) => self.toast(&format!("Could not save the token: {e:#}"), true),
        }
    }

    fn set_theme(&mut self, i: i32) {
        let ui = self.ui();
        let names: Vec<SharedString> = ui.global::<Theme>().get_names().iter().collect();
        if let Some(n) = names.get(i as usize) {
            self.settings.theme = n.to_string();
            ui.global::<Theme>().set_index(i);
            self.save_settings();
            self.sync_prefs();
        }
    }

    fn set_flag(&mut self, id: &str, v: bool) {
        match id {
            "check-on-startup" => self.settings.check_on_startup = v,
            "parallel-downloads" => self.settings.parallel_downloads = v,
            "hover-opens" => {
                self.settings.hover_opens = v;
                self.ui().set_hover_opens(v);
            }
            "native-wayland" => self.settings.native_wayland = v,
            "single-instance" => self.settings.single_instance = v,
            "app-subdirs" => self.settings.dirs.app_subdirs = v,
            _ => return,
        }
        self.save_settings();
        self.sync_prefs();
    }

    fn set_plasma(&mut self, v: bool) {
        let result = if v {
            crate::plasma::install(&self.settings.dirs).map(drop)
        } else {
            crate::plasma::remove()
        };
        match result {
            Ok(()) if v => self.toast("Plasma will show these entries from the next login", false),
            Ok(()) => self.toast("Plasma script removed: takes effect at the next login", false),
            Err(e) => self.toast(&format!("Could not change the Plasma script: {e:#}"), true),
        }
        self.sync_prefs();
    }

    // --------------------------------------------------------- self update

    /// Yoink keeps itself up to date as an app in the list, like any other
    /// (as on Android): Options says whether it is there, and offers to add it.
    fn sync_self(&self) {
        let ui = self.ui();
        let p = ui.global::<Prefs>();
        let listed = self.library.apps.iter().any(|a| a.is_yoink());
        p.set_self_listed(listed);
        let status = if self.restart_into.is_some() {
            "A new version is installed: restart Yoink to use it."
        } else if listed {
            "Yoink is in your apps: it is checked and updated with them, and gets a desktop entry if its deployment asks for one, like any app."
        } else {
            "To keep Yoink up to date, add it to your apps: it is then checked and updated with them."
        };
        p.set_self_status(status.into());
        ui.global::<Apps>().set_restart_ready(self.restart_into.is_some());
    }

    /// Yoink's place in the applications menu follows its own deployment's
    /// desktop setting, like any app's: an entry it wrote for itself (an
    /// older version's option) goes, unless that deployment wants one.
    fn retire_menu_entry(&self) {
        let wanted = self.library.apps.iter().filter(|a| a.is_yoink()).any(|a| {
            a.deployments
                .iter()
                .any(|d| d.desktop && matches!(d.kind, Kind::AppImage | Kind::Binary))
        });
        crate::desktop::retire_menu_entry(&self.settings.dirs, wanted);
    }

    /// Opens the editor on Yoink's own repository, ready to pick its build.
    fn add_self(&mut self) {
        if let Some(i) = self.library.apps.iter().position(|a| a.is_yoink()) {
            self.open_editor(Some(i));
            return;
        }
        self.open_editor(None);
        let repo = format!("{}/{}", crate::library::YOINK_OWNER, crate::library::YOINK_REPO);
        self.ui().global::<Editor>().set_repo(repo.into());
        self.editor_fetch();
    }

    fn restart(&mut self) {
        if self.occupied() {
            return;
        }
        // The new version first, else what runs now (as it was started).
        let mut candidates: Vec<PathBuf> = Vec::new();
        for p in self.restart_into.iter().cloned().chain(plan::running_exe()) {
            if p.is_file() && !candidates.contains(&p) {
                candidates.push(p);
            }
        }
        if candidates.is_empty() {
            self.toast("Could not restart: cannot tell where Yoink is", true);
            return;
        }
        self.remember_window();
        self.save_settings();
        let mut errors = Vec::new();
        for exe in candidates {
            match spawn_exe(&exe) {
                Ok(()) => {
                    let _ = slint::quit_event_loop();
                    return;
                }
                Err(e) => {
                    log::warn!("could not start {}: {e}", exe.display());
                    errors.push(format!("{}: {e}", tilde(&exe)));
                }
            }
        }
        self.toast(&format!("Could not restart: {}", errors.join("; ")), true);
    }

    // -------------------------------------------------------------- window

    /// Notes whether the window is maximized, and the size and place it
    /// had when it last was not (or before it was minimized).
    fn remember_window(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let w = ui.window();
        if !w.is_minimized() {
            self.settings.maximized = w.is_maximized();
            self.with_winit(note_geometry);
        }
        let Some(g) = RESTORED.with(|r| r.get()) else { return };
        let scale = w.scale_factor();
        let (width, height) = (g.width as f32 / scale, g.height as f32 / scale);
        if width > 100.0 && height > 100.0 {
            self.settings.width = width;
            self.settings.height = height;
        }
        if let Some((x, y)) = g.position {
            self.settings.x = Some(x);
            self.settings.y = Some(y);
        }
    }

    /// A place remembered from another arrangement of screens can be off
    /// all of them now: then the window goes to the middle of the primary
    /// screen.
    fn keep_on_screen(&self) {
        if self.settings.x.is_none() {
            return;
        }
        self.with_winit(|w| {
            let Ok(pos) = w.outer_position() else { return };
            let size = w.outer_size();
            // A corner of the title bar must be on a screen.
            let (x, y) = (pos.x + 40, pos.y + 20);
            let mut monitors = w.available_monitors().peekable();
            if monitors.peek().is_none() {
                return;
            }
            let visible = monitors.any(|m| {
                let (mp, ms) = (m.position(), m.size());
                x >= mp.x && y >= mp.y && x < mp.x + ms.width as i32 && y < mp.y + ms.height as i32
            });
            if visible {
                return;
            }
            let Some(m) = w.primary_monitor().or_else(|| w.available_monitors().next()) else { return };
            let (mp, ms) = (m.position(), m.size());
            let cx = mp.x + (ms.width as i32 - size.width as i32).max(0) / 2;
            let cy = mp.y + (ms.height as i32 - size.height as i32).max(0) / 2;
            w.set_outer_position(slint::winit_030::winit::dpi::PhysicalPosition::new(cx, cy));
        });
    }

    /// Once the window manager has taken over a move or a resize, the
    /// button's release goes to it: without one, the element pressed would
    /// keep the pointer (as in Chippy).
    fn release_pointer(&self) {
        let (x, y) = CURSOR.with(|c| c.get());
        let position = slint::LogicalPosition::new(x, y);
        let weak = self.ui.clone();
        slint::Timer::single_shot(Duration::ZERO, move || {
            let Some(ui) = weak.upgrade() else { return };
            let w = ui.window();
            w.dispatch_event(slint::platform::WindowEvent::PointerReleased {
                position,
                button: slint::platform::PointerEventButton::Left,
            });
            w.dispatch_event(slint::platform::WindowEvent::PointerExited);
        });
    }

    fn with_winit(&self, f: impl FnOnce(&slint::winit_030::winit::window::Window)) {
        use slint::winit_030::WinitWindowAccessor;
        if let Some(ui) = self.ui.upgrade() {
            ui.window().with_winit_window(f);
        }
    }
}

/// The window's place and size, in physical pixels.
#[derive(Clone, Copy)]
struct Geometry {
    position: Option<(i32, i32)>,
    width: u32,
    height: u32,
}

/// Notes the window's place and size while it is neither maximized nor
/// minimized, so that is what is remembered even if it is closed maximized.
fn note_geometry(w: &slint::winit_030::winit::window::Window) {
    if w.is_maximized() || w.is_minimized() == Some(true) || w.fullscreen().is_some() {
        return;
    }
    let size = w.inner_size();
    if size.width == 0 || size.height == 0 {
        return;
    }
    // Native Wayland cannot tell where a window is; keep the last place known.
    let position = w
        .outer_position()
        .ok()
        .map(|p| (p.x, p.y))
        .or_else(|| RESTORED.with(|r| r.get()).and_then(|g| g.position));
    RESTORED.with(|r| r.set(Some(Geometry { position, width: size.width, height: size.height })));
}

