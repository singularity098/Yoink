//! What the window and the command line share: preparing an update,
//! recording what an applied plan put in place, picking a file from what a
//! channel offers, icons, and the marks that keep the two from writing the
//! library at the same time. Nothing here knows about the window.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::config::{self, data_dir, Dirs, DIR_INFO};
use crate::detect;
use crate::forge::{self, Forge, Offer, Remote};
use crate::library::{App, Channel, Deployment, IconSource, Installed, Kind, Library};
use crate::pattern;
use crate::plan::{self, Pick, PlanContext, Prep, Task};

/// The folders a removal never prunes above: the deployment folders and the
/// home folder.
pub fn stop_dirs(dirs: &Dirs) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = DIR_INFO.iter().filter_map(|d| dirs.path(d.0).ok()).collect();
    v.extend(dirs.desktop().ok());
    v.extend(dirs.icons().ok());
    if let Some(h) = std::env::var_os("HOME") {
        v.push(PathBuf::from(h));
    }
    v
}

/// Where preparing a deployment has got to.
pub enum Step {
    Checking,
    /// Bytes so far, of the total (the size GitHub gave when the server
    /// does not say).
    Downloading(u64, u64),
    LookingInside,
}

/// Resolves (unless `remote` is known already), downloads, checks and
/// unpacks one deployment's build and works out its plan.
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    forge: &dyn Forge,
    ctx: &PlanContext,
    app: &App,
    dep: &Deployment,
    remote: Option<Remote>,
    force: bool,
    cancel: &AtomicBool,
    step: &mut dyn FnMut(Step),
) -> anyhow::Result<Prep> {
    step(Step::Checking);
    let up_to_date = |r: &Remote| !force && dep.installed.as_ref().is_some_and(|i| i.key == r.key);
    let slot = format!("{}/{}", app.id, dep.id);
    let fetch = |r: &Remote, step: &mut dyn FnMut(Step)| {
        plan::stage(forge, &slot, r, !plan::saved_whole(app, dep), cancel, &mut |done, total| {
            step(Step::Downloading(done, total.unwrap_or(r.size).max(1)))
        })
    };
    let known = remote.is_some();
    let mut remote = match remote {
        Some(r) => r,
        None => forge.resolve(&dep.channel, &dep.pattern)?,
    };
    if up_to_date(&remote) {
        return Ok(Prep::UpToDate);
    }
    let staged = match fetch(&remote, step) {
        // Found by an earlier check, and gone since: a rolling release
        // replaced its files, or an artifact expired. There is a newer one.
        Err(e) if known && matches!(crate::http::status_of(&e), Some(404 | 410)) => {
            step(Step::Checking);
            let again = forge.resolve(&dep.channel, &dep.pattern)?;
            if again.key == remote.key {
                return Err(e);
            }
            if up_to_date(&again) {
                return Ok(Prep::UpToDate);
            }
            remote = again;
            fetch(&remote, step)?
        }
        r => r?,
    };
    step(Step::LookingInside);
    plan::build(ctx, app, dep, &remote, &staged)
}

/// What recording an applied task found.
#[derive(Default)]
pub struct Recorded {
    pub ok: bool,
    /// The app's icon changed (the package brought one).
    pub icon_changed: bool,
    /// Yoink itself was updated: the executable a restart runs.
    pub yoink_exe: Option<PathBuf>,
}

/// Records in the library what an applied (or failed) task put in place or
/// removed. A removal of a whole app leaves the app itself in the library:
/// the caller drops it once everything went well.
pub fn record(library: &mut Library, task: &Task, placed: Vec<PathBuf>, result: &Result<(), String>) -> Recorded {
    let mut out = Recorded::default();
    let Some(app) = library.app_mut(&task.app_id) else { return out };
    if task.removal {
        if result.is_ok() {
            for d in &mut app.deployments {
                if task.dep_id.is_empty() || d.id == task.dep_id {
                    d.installed = None;
                }
            }
            out.ok = true;
        }
        return out;
    }
    let is_yoink = app.is_yoink();
    let Some(dep) = app.deployments.iter_mut().find(|d| d.id == task.dep_id) else {
        return out;
    };
    if result.is_err() {
        // Keep track of what was put in place, so it is cleaned up by the
        // next update or a removal.
        if let Some(inst) = &mut dep.installed {
            for p in placed {
                if !inst.files.contains(&p) {
                    inst.files.push(p);
                }
            }
        } else if !placed.is_empty() {
            dep.installed = Some(Installed {
                key: String::new(),
                version: "incomplete".into(),
                files: placed,
                when: crate::now(),
            });
        }
        return out;
    }
    out.ok = true;
    if is_yoink && matches!(dep.kind, Kind::AppImage | Kind::Binary) {
        out.yoink_exe = task.exe.clone();
    }
    dep.installed = Some(Installed {
        key: task.remote.as_ref().map(|r| r.key.clone()).unwrap_or_default(),
        version: task.to.clone(),
        files: task.new_files.clone(),
        when: crate::now(),
    });
    // The package's own icon is better than an avatar, even for an app that
    // follows the repository's icon (only an icon file found in the
    // repository is kept then).
    if let Some((bytes, ext, source)) = &task.icon {
        let keep = match app.icon_source {
            IconSource::Custom => true,
            IconSource::Repo => app.icon_auto,
            _ => false,
        };
        if !keep {
            if let Ok(file) = save_icon(&app.id, app.icon.as_deref(), bytes, ext) {
                app.icon = Some(file);
                app.icon_source = *source;
                out.icon_changed = true;
            }
        }
    }
    out
}

/// Remembers what was picked for a question a plan asked (which file inside
/// the package, which VST2 plugins), as globs that later versions match.
pub fn apply_pick(library: &mut Library, pick: &Pick, chosen: &[&str]) {
    let globs: Vec<String> = chosen.iter().map(|o| pattern::derive(o, Some(&pick.version))).collect();
    let Some(app) = library.app_mut(&pick.app_id) else { return };
    let Some(d) = app.deployments.iter_mut().find(|d| d.id == pick.dep_id) else { return };
    if pick.vst2 {
        if globs.is_empty() {
            d.formats.vst2 = false;
        } else {
            d.vst2 = globs;
        }
    } else {
        d.inner = globs.into_iter().next().unwrap_or_default();
    }
}

/// What a new app's channels offer: Releases, then (when Releases offer
/// nothing) the newest Actions builds.
pub fn first_offers(forge: &dyn Forge) -> Vec<(Channel, anyhow::Result<Offer>)> {
    let mut offers = Vec::new();
    let rel = Channel::Releases { prerelease: false };
    let r = forge.offer(&rel);
    let empty = r.as_ref().map(|o| o.files.is_empty()).unwrap_or(true);
    offers.push((rel, r));
    if empty {
        let act = Channel::Actions {
            workflow: String::new(),
            branch: String::new(),
        };
        let r = forge.offer(&act);
        offers.push((act, r));
    }
    offers
}

/// The pattern for a file a channel offers: its version numbers (and, for
/// Releases, the tag) become `*`.
pub fn pattern_for(offer: &Offer, channel: &Channel, file_name: &str) -> String {
    let tag = match channel {
        Channel::Releases { .. } => Some(offer.version.as_str()),
        Channel::Actions { .. } => None,
    };
    pattern::derive(file_name, tag)
}

/// The most likely file on offer that no pattern in `taken` already
/// matches: its index in the offer.
pub fn auto_pick(offer: &Offer, taken: &[String]) -> Option<usize> {
    let free: Vec<(usize, &str)> = offer
        .files
        .iter()
        .enumerate()
        .filter(|(_, f)| !taken.iter().any(|p| !p.is_empty() && pattern::glob_match(p, &f.name)))
        .map(|(i, f)| (i, f.name.as_str()))
        .collect();
    let best = detect::best_candidate(free.iter().map(|(_, n)| *n))?;
    Some(free[best].0)
}

/// The same for an additional download: an APK if a free one is on offer,
/// as that is what goes along with a desktop app.
pub fn auto_pick_extra(offer: &Offer, taken: &[String]) -> Option<usize> {
    let free = |name: &str| !taken.iter().any(|p| !p.is_empty() && pattern::glob_match(p, name));
    offer
        .files
        .iter()
        .position(|f| detect::guess_kind(&f.name) == Kind::Apk && free(&f.name))
        .or_else(|| auto_pick(offer, taken))
}

/// Points a deployment at a file (its pattern), taking the kind the file
/// looks like. The choices made inside the previous file go.
pub fn set_file(dep: &mut Deployment, pattern: String, kind: Kind) {
    set_kind(dep, kind);
    dep.pattern = pattern;
    dep.inner.clear();
    dep.vst2.clear();
}

/// Changes a deployment's kind; a new kind gets its own default for the
/// desktop entry, and the file picked inside the package goes.
pub fn set_kind(dep: &mut Deployment, kind: Kind) {
    if dep.kind != kind {
        dep.desktop = kind.has_desktop_entry();
        dep.inner.clear();
    }
    dep.kind = kind;
}

/// Puts a freshly fetched repository icon in place for an app that follows
/// the repository's, when it differs from the one it has. True when it
/// changed (the library needs saving).
pub fn follow_icon(app: &mut App, icon: forge::Icon) -> bool {
    if !app.icon_auto || app.icon_source == IconSource::Custom {
        return false;
    }
    // An avatar (the repository has no icon) never replaces the package's
    // own icon.
    if icon.source == IconSource::Avatar && app.icon_source == IconSource::AppImage {
        return false;
    }
    let same = app
        .icon_path()
        .and_then(|p| std::fs::read(p).ok())
        .is_some_and(|old| old == icon.bytes);
    if same && app.icon_source == icon.source {
        return false;
    }
    match save_icon(&app.id, app.icon.as_deref(), &icon.bytes, icon.ext) {
        Ok(file) => {
            app.icon = Some(file);
            app.icon_source = icon.source;
            true
        }
        Err(e) => {
            log::warn!("could not save the icon: {e:#}");
            false
        }
    }
}

/// When Yoink starts: if the desktop entry its own deployment wrote shows
/// another version's icon (an update from a package without one leaves
/// the old version's), puts this version's in place and records the new
/// file in the deployment. Only for the deployment this Yoink runs from,
/// and not when its icon was picked by hand. Says whether the library
/// changed.
pub fn refresh_own_icon(library: &mut Library) -> bool {
    let Some(running) = crate::plan::running_exe() else { return false };
    let mut changed = false;
    for app in library.apps.iter_mut().filter(|a| a.is_yoink() && a.icon_source != IconSource::Custom) {
        for dep in &mut app.deployments {
            let Some(inst) = &mut dep.installed else { continue };
            if !inst.files.iter().any(|f| crate::plan::same_file(f, &running)) {
                continue;
            }
            let entries: Vec<PathBuf> = inst
                .files
                .iter()
                .filter(|f| f.file_name().is_some_and(|n| n == "yoink.desktop"))
                .cloned()
                .collect();
            for entry in entries {
                match crate::desktop::refresh_deployed_icon(&entry) {
                    Ok(Some((old, new))) => {
                        inst.files.retain(|f| *f != old && *f != new);
                        inst.files.push(new);
                        changed = true;
                    }
                    Ok(None) => {}
                    Err(e) => log::warn!("could not update Yoink's icon: {e:#}"),
                }
            }
        }
    }
    changed
}

/// Saves an app's icon as `<id>.<ext>` in Yoink's icons folder (removing
/// one of another type), returning its file name.
pub fn save_icon(id: &str, old: Option<&str>, bytes: &[u8], ext: &str) -> anyhow::Result<String> {
    let dir = crate::library::icons_dir();
    std::fs::create_dir_all(&dir)?;
    let file = format!("{}.{ext}", crate::library::slug(id));
    if let Some(old) = old {
        if old != file {
            let _ = std::fs::remove_file(dir.join(old));
        }
    }
    config::write_atomic(&dir.join(&file), bytes)?;
    Ok(file)
}

/// Takes an app out of the library (its files stay), with its icon.
pub fn drop_app(library: &mut Library, id: &str) {
    if let Some(p) = library.app(id).and_then(|a| a.icon_path()) {
        let _ = std::fs::remove_file(p);
    }
    library.apps.retain(|a| a.id != id);
}

// ------------------------------------------------------------------ marks

/// The window keeps the library in memory and saves it whole, so it would
/// undo what the command line changed meanwhile. While it is open, its
/// process id is in this file.
fn window_mark() -> PathBuf {
    data_dir().join("window.pid")
}

/// Held by a command that changes the library, so two never overlap.
fn cli_lock() -> PathBuf {
    data_dir().join("cli.lock")
}

/// Whether a process with this id is running and is Yoink.
fn is_yoink_process(pid: u32) -> bool {
    if pid == std::process::id() {
        return false;
    }
    let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    let argv0 = cmdline.split(|b| *b == 0).next().unwrap_or(&[]);
    let argv0 = String::from_utf8_lossy(argv0);
    let base = argv0.rsplit('/').next().unwrap_or(&argv0).to_ascii_lowercase();
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    base.contains("yoink") || comm.trim().to_ascii_lowercase().contains("yoink")
}

fn pid_in(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// The window's process, if it is open.
pub fn window_open() -> Option<u32> {
    pid_in(&window_mark()).filter(|p| is_yoink_process(*p))
}

/// The command changing the library at the moment, if any.
pub fn command_running() -> Option<u32> {
    pid_in(&cli_lock()).filter(|p| is_yoink_process(*p))
}

/// Says the window is open, until dropped.
pub struct WindowMark;

impl WindowMark {
    pub fn set() -> WindowMark {
        if let Err(e) = config::write_atomic(&window_mark(), std::process::id().to_string().as_bytes()) {
            log::warn!("could not mark the window as open: {e:#}");
        }
        WindowMark
    }
}

impl Drop for WindowMark {
    fn drop(&mut self) {
        if pid_in(&window_mark()) == Some(std::process::id()) {
            let _ = std::fs::remove_file(window_mark());
        }
    }
}

/// Held while the command line changes the library or the settings.
pub struct CliLock(PathBuf);

impl CliLock {
    /// Fails when the window is open or another command is changing things.
    pub fn take() -> anyhow::Result<CliLock> {
        if let Some(pid) = window_open() {
            anyhow::bail!(
                "Yoink's window is open (process {pid}): close it first, or it would undo these changes when it next saves"
            );
        }
        let path = cli_lock();
        std::fs::create_dir_all(data_dir())?;
        for _ in 0..2 {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut f) => {
                    use std::io::Write;
                    let _ = write!(f, "{}", std::process::id());
                    let lock = CliLock(path);
                    // One opened just now may not have seen the lock.
                    if let Some(pid) = window_open() {
                        anyhow::bail!("Yoink's window is open (process {pid}): close it first");
                    }
                    return Ok(lock);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if let Some(pid) = pid_in(&path).filter(|p| is_yoink_process(*p)) {
                        anyhow::bail!("another yoink command (process {pid}) is changing things: wait for it to finish");
                    }
                    // Left behind by one that did not finish.
                    let _ = std::fs::remove_file(&path);
                }
                Err(e) => return Err(e.into()),
            }
        }
        anyhow::bail!("could not take {}", path.display())
    }
}

impl Drop for CliLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::Candidate;

    fn offer(names: &[&str]) -> Offer {
        Offer {
            files: names
                .iter()
                .map(|n| Candidate {
                    name: n.to_string(),
                    size: 1,
                })
                .collect(),
            version: "v1.2.3".into(),
            note: String::new(),
        }
    }

    #[test]
    fn auto_pick_skips_taken_files() {
        let o = offer(&["app-1.2.3-x86_64.AppImage", "app-1.2.3.apk"]);
        let first = auto_pick(&o, &[]).unwrap();
        let p = pattern_for(&o, &Channel::Releases { prerelease: false }, &o.files[first].name);
        let second = auto_pick(&o, &[p]);
        assert_ne!(Some(first), second);
    }

    /// Offers build 2 (or, once told so, build 1 again) and no longer has
    /// build 1's file.
    struct Rolling {
        newest: u32,
    }

    fn build(n: u32) -> Remote {
        Remote {
            key: format!("k{n}"),
            version: format!("v{n}"),
            file_name: "tool".into(),
            size: 4,
            url: format!("u{n}"),
            accept: String::new(),
            needs_token: false,
            checksum: None,
            note: String::new(),
            web: String::new(),
            published: String::new(),
        }
    }

    impl Forge for Rolling {
        fn info(&self) -> anyhow::Result<forge::RepoInfo> {
            unreachable!()
        }
        fn offer(&self, _: &Channel) -> anyhow::Result<Offer> {
            unreachable!()
        }
        fn resolve(&self, _: &Channel, _: &str) -> anyhow::Result<Remote> {
            Ok(build(self.newest))
        }
        fn download(
            &self,
            url: &str,
            _: &str,
            dest: &Path,
            _: &AtomicBool,
            _: &mut dyn FnMut(u64, Option<u64>),
        ) -> anyhow::Result<()> {
            if url == "u1" {
                return Err(crate::http::HttpError { status: 404, message: "gone".into() }.into());
            }
            Ok(std::fs::write(dest, b"#!/bin/sh\n")?)
        }
        fn fetch_small(&self, _: &str, _: &str) -> anyhow::Result<Vec<u8>> {
            unreachable!()
        }
        fn icon(&self) -> anyhow::Result<Option<forge::Icon>> {
            unreachable!()
        }
    }

    #[test]
    fn a_build_gone_since_the_check_is_looked_up_again() {
        let tmp = tempfile::tempdir().unwrap();
        // Where it stages.
        std::env::set_var("YOINK_HOME", tmp.path());
        let dirs = Dirs {
            bin: tmp.path().join("bin").display().to_string(),
            ..Dirs::default()
        };
        let library = Library::default();
        let ctx = PlanContext { dirs: &dirs, library: &library };
        let dep = Deployment::new("1".into(), Channel::Releases { prerelease: false }, Kind::Binary, "tool".into());
        let app = App {
            id: "o-tool".into(),
            name: "Tool".into(),
            source: crate::library::Source::parse("o/tool").unwrap(),
            icon: None,
            icon_source: IconSource::None,
            icon_auto: false,
            description: String::new(),
            group: String::new(),
            deployments: vec![dep.clone()],
        };
        let go = |newest| {
            let cancel = AtomicBool::new(false);
            prepare(&Rolling { newest }, &ctx, &app, &dep, Some(build(1)), false, &cancel, &mut |_| {})
        };
        let Prep::Ready(t) = go(2).unwrap() else { panic!("not ready") };
        assert_eq!(t.to, "v2");
        assert_eq!(t.remote.unwrap().key, "k2");
        // Nothing newer: the error stands, rather than asking forever.
        assert!(go(1).is_err());
    }

    #[test]
    fn set_file_resets_choices() {
        let mut d = Deployment::new("1".into(), Channel::Releases { prerelease: false }, Kind::Plugin, "a*".into());
        d.inner = "x".into();
        d.vst2 = vec!["y".into()];
        d.desktop = false;
        set_file(&mut d, "b*".into(), Kind::AppImage);
        assert_eq!(d.pattern, "b*");
        assert!(d.inner.is_empty() && d.vst2.is_empty());
        assert!(d.desktop);
    }
}

/// How many apps are prepared (downloaded) at once with *Simultaneous
/// downloads* on, as on Android.
pub const PARALLEL_DOWNLOADS: usize = 3;

/// Runs `f` on every job, `threads` at a time (at least one), and returns
/// the results in the jobs' order.
pub fn run_jobs<T: Send, R: Send>(jobs: Vec<T>, threads: usize, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let n = jobs.len();
    let queue = std::sync::Mutex::new(jobs.into_iter().enumerate());
    let results = std::sync::Mutex::new((0..n).map(|_| None).collect::<Vec<Option<R>>>());
    std::thread::scope(|s| {
        for _ in 0..threads.clamp(1, n.max(1)) {
            s.spawn(|| loop {
                // Take the next job, letting go of the queue before running it.
                let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                let Some((i, job)) = next else { break };
                let r = f(job);
                results.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(r);
            });
        }
    });
    results.into_inner().unwrap_or_else(|e| e.into_inner()).into_iter().flatten().collect()
}

#[cfg(test)]
mod run_jobs_tests {
    use super::run_jobs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn keeps_order_and_limits_threads() {
        let running = AtomicUsize::new(0);
        let most = AtomicUsize::new(0);
        let out = run_jobs((0..20).collect(), 3, |i: u64| {
            let now = running.fetch_add(1, Ordering::SeqCst) + 1;
            most.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(5 * (20 - i)));
            running.fetch_sub(1, Ordering::SeqCst);
            i * 2
        });
        assert_eq!(out, (0..20).map(|i| i * 2).collect::<Vec<_>>());
        assert!(most.load(Ordering::SeqCst) <= 3);
        assert!(most.load(Ordering::SeqCst) > 1);
        assert_eq!(run_jobs(Vec::<u8>::new(), 3, |x| x), Vec::<u8>::new());
        assert_eq!(run_jobs(vec![1, 2], 1, |x| x + 1), vec![2, 3]);
    }
}
