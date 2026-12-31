//! The command line: everything the window does to apps (adding, editing,
//! checking, updating, removing) and to the options, for scripts and
//! terminals. It shows the same plan the window does and changes nothing
//! until it is confirmed (or `--yes` is given).

use std::collections::HashSet;
use std::io::{BufRead, IsTerminal, Write};
use std::sync::atomic::AtomicBool;

use anyhow::{anyhow, bail, Context, Result};

use crate::config::{tilde, Settings, DIR_INFO};
use crate::detect;
use crate::forge::{self, Offer, Remote};
use crate::library::{App, Channel, Deployment, IconSource, Kind, Library, Source};
use crate::ops::{self, CliLock, Step};
use crate::plan::{self, human_size, Pick, PlanContext, Prep, Task};
use crate::secret;

/// `yoink check --exit-code` exits with this when updates are waiting (as
/// `dnf check-update` does).
pub const UPDATES_AVAILABLE: u8 = 100;

pub const USAGE: &str = "\
Usage: yoink [COMMAND] [OPTIONS]

With no command, opens the window.

Apps (APP is an app's id, its name or its repository, owner/name):
  list [--json]                    the apps and what each deployment installed
  info APP [--json]                everything about one app
  check [APP...] [--json] [--exit-code]
                                   what is new upstream (nothing is downloaded);
                                   --exit-code exits with 100 when updates wait
  update [APP...] [--force] [--dry-run] [-y]
                                   download the updates (or what is not installed
                                   yet), show the plan, then apply it; --force
                                   reinstalls the current build
  add OWNER/REPO [DEPLOYMENT OPTIONS] [--name NAME] [--icon FILE|URL]
                 [--group NAME] [--again] [--install [--dry-run] [-y]]
                                   add an app; without --pattern, Yoink picks the
                                   likeliest file, as the window does
  edit APP [--deployment ID | --new-deployment] [DEPLOYMENT OPTIONS]
           [--name NAME] [--icon FILE|URL] [--follow-repo-icon | --no-follow-repo-icon]
           [--group NAME]
                                   change an app, one of its deployments, or add one;
                                   --group puts it in a group (an empty NAME takes it out)
  remove APP [--deployment ID] [--keep-files] [--dry-run] [-y]
                                   delete what it installed and stop managing it;
                                   --keep-files only stops managing it

Deployment options:
  --channel releases|pre|actions   Releases, Releases with pre-releases, or the
                                   builds from Actions runs
  --workflow FILE  --branch NAME   which Actions runs (empty: any workflow, the
                                   default branch)
  --pattern GLOB                   the release asset or artifact to download
                                   (* and ? match anything)
  --kind appimage|binary|plugin|apk
  --inner GLOB                     the file to use inside the package, when it
                                   holds several (the AppImage, APK, executable)
  --vst2 GLOB                      a VST2 .so to install (repeat for more)
  --formats LIST                   plugin formats to install: vst2,vst3,lv2,clap
  --install-name NAME              the executable's name in the bin folder
  --desktop | --no-desktop         write a desktop entry (AppImages, binaries)
  --additional | --no-additional   an additional download: only saved, not installed;
                                   an icon by the app's name in the window, not a
                                   line on its card

Options and token:
  options [KEY [VALUE]]            show the options, one of them, or set one
  token [status | set | clear]     the GitHub token; `set` reads it from stdin

Looking without changing anything:
  probe OWNER/REPO [releases|pre|actions[:BRANCH]] [PATTERN]
                                   what a repository offers, and which file a
                                   pattern would install (no downloads)
  inspect FILE                     what Yoink finds inside a package

  --plasma-status | --install-plasma-env | --remove-plasma-env
                                   the KDE Plasma script for a share folder of
                                   your own: app menu entries, file types and
                                   icons (see the README)
  --version | --help

Common options: -y/--yes applies without asking (needed when not run from a
terminal), -q/--quiet prints no progress, --dry-run shows the plan and stops.
Commands that change things refuse to run while the window is open.

Exit status: 0 done, 1 something failed, 100 updates waiting (check --exit-code).

Environment:
  YOINK_HOME      keep settings, library and cache below this folder
  YOINK_WAYLAND   1 for native Wayland, 0 for XWayland
  SLINT_BACKEND   e.g. winit-software when no OpenGL is available";

/// The commands this module runs (the rest is `main`'s).
pub const COMMANDS: &[&str] = &[
    "list", "ls", "info", "show", "check", "update", "upgrade", "add", "edit", "remove", "rm", "options",
    "config", "token", "probe", "inspect", "help",
];

/// Runs a command, returning the exit status.
pub fn run(command: &str, args: &[String]) -> Result<u8> {
    match command {
        "list" | "ls" => list(args),
        "info" | "show" => info(args),
        "check" => check(args),
        "update" | "upgrade" => update_cmd(args),
        "add" => add(args),
        "edit" => edit(args),
        "remove" | "rm" => remove(args),
        "options" | "config" => options(args),
        "token" => token(args),
        "probe" => crate::probe(args).map(|_| 0),
        "inspect" => {
            let p = parse(args, &[], &[])?;
            let [file] = p.pos.as_slice() else { bail!("inspect needs one FILE") };
            crate::inspect(std::path::Path::new(file)).map(|_| 0)
        }
        "help" => {
            println!("{USAGE}");
            Ok(0)
        }
        _ => bail!("unknown command {command} (see yoink --help)"),
    }
}

// ------------------------------------------------------------- arguments

struct Parsed {
    pos: Vec<String>,
    flags: HashSet<String>,
    values: Vec<(String, String)>,
}

impl Parsed {
    fn flag(&self, name: &str) -> bool {
        self.flags.contains(name)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.values.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    fn all(&self, name: &str) -> Vec<&str> {
        self.values.iter().filter(|(k, _)| k == name).map(|(_, v)| v.as_str()).collect()
    }

    fn has(&self, name: &str) -> bool {
        self.flag(name) || self.value(name).is_some()
    }
}

const COMMON_FLAGS: &[&str] = &["yes", "quiet", "json", "dry-run"];

const DEP_VALUES: &[&str] = &[
    "channel",
    "workflow",
    "branch",
    "pattern",
    "kind",
    "inner",
    "vst2",
    "formats",
    "install-name",
];
const DEP_FLAGS: &[&str] = &["desktop", "no-desktop", "additional", "no-additional"];

/// Splits arguments into positional ones, flags and options with values
/// (`--name value` or `--name=value`). `-y` and `-q` are `--yes` and
/// `--quiet`; `--` ends the options.
fn parse(args: &[String], with_value: &[&str], flags: &[&str]) -> Result<Parsed> {
    let mut p = Parsed {
        pos: Vec::new(),
        flags: HashSet::new(),
        values: Vec::new(),
    };
    let mut it = args.iter();
    let mut only_pos = false;
    while let Some(a) = it.next() {
        if only_pos || a == "-" || !a.starts_with('-') {
            p.pos.push(a.clone());
            continue;
        }
        if a == "--" {
            only_pos = true;
            continue;
        }
        let (name, inline) = match a.as_str() {
            "-y" => ("yes".to_string(), None),
            "-q" => ("quiet".to_string(), None),
            _ => match a.strip_prefix("--") {
                Some(rest) => match rest.split_once('=') {
                    Some((n, v)) => (n.to_string(), Some(v.to_string())),
                    None => (rest.to_string(), None),
                },
                None => bail!("unknown option {a} (see yoink --help)"),
            },
        };
        if with_value.contains(&name.as_str()) {
            let v = match inline {
                Some(v) => v,
                None => it.next().cloned().ok_or_else(|| anyhow!("--{name} needs a value"))?,
            };
            p.values.push((name, v));
        } else if flags.contains(&name.as_str()) || COMMON_FLAGS.contains(&name.as_str()) {
            if inline.is_some() {
                bail!("--{name} takes no value");
            }
            p.flags.insert(name);
        } else {
            bail!("unknown option --{name} (see yoink --help)");
        }
    }
    Ok(p)
}

fn interactive() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

fn ask(question: &str) -> Result<String> {
    eprint!("{question}");
    std::io::stderr().flush()?;
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line)? == 0 {
        bail!("no answer (end of input)");
    }
    Ok(line.trim().to_string())
}

/// Whether to go ahead: `--yes`, or asked on a terminal.
fn confirm(p: &Parsed, question: &str) -> Result<bool> {
    if p.flag("yes") {
        return Ok(true);
    }
    if !interactive() {
        bail!("not run from a terminal, so nothing was changed: pass --yes to go ahead without asking");
    }
    let a = ask(&format!("{question} [y/N] "))?;
    Ok(matches!(a.to_ascii_lowercase().as_str(), "y" | "yes"))
}

/// Progress on stderr: one line rewritten in place on a terminal, the
/// steps that matter otherwise.
struct Progress {
    quiet: bool,
    tty: bool,
    shown: bool,
}

impl Progress {
    fn new(quiet: bool) -> Progress {
        Progress {
            quiet,
            tty: std::io::stderr().is_terminal(),
            shown: false,
        }
    }

    /// A passing state (rewritten on a terminal, left out otherwise).
    fn transient(&mut self, text: &str) {
        if self.quiet || !self.tty {
            return;
        }
        eprint!("\r\x1b[K{text}");
        let _ = std::io::stderr().flush();
        self.shown = true;
    }

    /// A line that stays.
    fn line(&mut self, text: &str) {
        self.clear();
        if !self.quiet {
            eprintln!("{text}");
        }
    }

    fn clear(&mut self) {
        if self.shown {
            eprint!("\r\x1b[K");
            self.shown = false;
        }
    }
}

// --------------------------------------------------------------- context

struct Ctx {
    settings: Settings,
    library: Library,
    token: Option<String>,
}

impl Ctx {
    /// For a command that only looks: it writes nothing, as the window or
    /// another command may be changing things.
    fn load() -> Ctx {
        Ctx {
            settings: Settings::load(),
            library: Library::load(),
            token: secret::load().map(|(t, _)| t),
        }
    }

    /// For a command that changes things, the lock taken.
    fn load_locked(_lock: &CliLock) -> Ctx {
        let mut ctx = Ctx::load();
        if crate::ops::refresh_own_icon(&mut ctx.library) {
            if let Err(e) = ctx.library.save() {
                log::warn!("could not save the library: {e:#}");
            }
        }
        ctx
    }

    /// Takes the lock, unless it is a dry run.
    fn load_for(dry: bool) -> Result<(Ctx, Option<CliLock>)> {
        if dry {
            plan::OWN_STAGING.store(true, std::sync::atomic::Ordering::Relaxed);
            return Ok((Ctx::load(), None));
        }
        let lock = CliLock::take()?;
        Ok((Ctx::load_locked(&lock), Some(lock)))
    }

    fn forge(&self, source: &Source) -> Box<dyn forge::Forge> {
        forge::forge(source, self.token.clone())
    }

    fn app(&self, sel: &str) -> Result<&App> {
        let id = find_app(&self.library, sel)?;
        Ok(self.library.app(&id).expect("found"))
    }
}

/// The id of the app `sel` names: its id, its repository or its name.
fn find_app(library: &Library, sel: &str) -> Result<String> {
    if let Some(a) = library.app(sel) {
        return Ok(a.id.clone());
    }
    let source = Source::parse(sel).map(|s| s.label().to_lowercase());
    let found: Vec<&App> = library
        .apps
        .iter()
        .filter(|a| {
            source.as_deref() == Some(a.source.label().to_lowercase().as_str())
                || a.name.eq_ignore_ascii_case(sel)
                || a.id.eq_ignore_ascii_case(sel)
                || match &a.source {
                    Source::Github { repo, .. } => repo.eq_ignore_ascii_case(sel),
                }
        })
        .collect();
    match found.as_slice() {
        [one] => Ok(one.id.clone()),
        [] => bail!("no app called {sel} (yoink list shows them)"),
        many => bail!(
            "{sel} could be any of {}: give its id",
            many.iter().map(|a| a.id.as_str()).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// The deployment `--deployment` names, or the only one.
fn find_dep<'a>(app: &'a App, p: &Parsed) -> Result<&'a Deployment> {
    match p.value("deployment") {
        Some(id) => app
            .deployments
            .iter()
            .find(|d| d.id == id)
            .ok_or_else(|| anyhow!("{} has no deployment {id} ({})", app.name, dep_list(app))),
        None => match app.deployments.as_slice() {
            [one] => Ok(one),
            _ => bail!("{} has several deployments: pick one with --deployment ({})", app.name, dep_list(app)),
        },
    }
}

fn dep_list(app: &App) -> String {
    app.deployments
        .iter()
        .map(|d| format!("{}: {}", d.id, d.label()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A date (UTC) from seconds since 1970.
fn date(secs: u64) -> String {
    // Howard Hinnant's days-to-civil.
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn installed_text(d: &Deployment) -> String {
    match &d.installed {
        Some(i) => format!("{} (installed {})", i.version, date(i.when)),
        None => "not installed".into(),
    }
}

fn json(v: &impl serde::Serialize) -> Result<u8> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(0)
}

// ---------------------------------------------------------- list, info

fn list(args: &[String]) -> Result<u8> {
    let p = parse(args, &[], &[])?;
    let ctx = Ctx::load();
    if p.flag("json") {
        return json(&ctx.library.apps);
    }
    if ctx.library.apps.is_empty() {
        println!("No apps yet: add one with yoink add OWNER/REPO");
        return Ok(0);
    }
    for app in &ctx.library.apps {
        let group = if app.group.is_empty() { String::new() } else { format!("  [{}]", app.group) };
        println!("{}  ({}, {}){group}", app.name, app.id, app.source.label());
        for d in &app.deployments {
            let extra = if app.is_extra(d) { "  (additional)" } else { "" };
            println!("  {}  {:<36} {}{extra}", d.id, d.label(), installed_text(d));
        }
    }
    Ok(0)
}

fn info(args: &[String]) -> Result<u8> {
    let p = parse(args, &[], &[])?;
    let [sel] = p.pos.as_slice() else { bail!("info needs one APP") };
    let ctx = Ctx::load();
    let app = ctx.app(sel)?;
    if p.flag("json") {
        return json(app);
    }
    print_app(app);
    Ok(0)
}

fn yes_no(b: bool) -> &'static str {
    if b {
        "yes"
    } else {
        "no"
    }
}

fn print_app(app: &App) {
    println!("{} ({})", app.name, app.id);
    println!("  repository     {}", app.source.web_url());
    if !app.description.is_empty() {
        println!("  description    {}", app.description);
    }
    if !app.group.is_empty() {
        println!("  group          {}", app.group);
    }
    let icon = match app.icon_path() {
        Some(p) => format!(
            "{} (from {}{})",
            tilde(&p),
            match app.icon_source {
                IconSource::None => "nowhere",
                IconSource::Avatar => "the owner's avatar",
                IconSource::Repo => "the repository",
                IconSource::AppImage => "the package",
                IconSource::Custom => "you",
            },
            if app.icon_auto { ", follows the repository" } else { "" }
        ),
        None => "none".into(),
    };
    println!("  icon           {icon}");
    for d in &app.deployments {
        print_dep(d);
    }
}

fn print_dep(d: &Deployment) {
    println!("Deployment {}: {}", d.id, d.label());
    println!("  file           {}", if d.pattern.is_empty() { "(none)" } else { &d.pattern });
    if !d.inner.is_empty() {
        println!("  inside         {}", d.inner);
    }
    if d.kind == Kind::Plugin {
        let f = &d.formats;
        let on: Vec<&str> = [("vst2", f.vst2), ("vst3", f.vst3), ("lv2", f.lv2), ("clap", f.clap)]
            .iter()
            .filter(|(_, b)| *b)
            .map(|(n, _)| *n)
            .collect();
        println!("  formats        {}", on.join(", "));
        if !d.vst2.is_empty() {
            println!("  vst2           {}", d.vst2.join(", "));
        }
    }
    if d.kind == Kind::Binary && !d.install_name.is_empty() {
        println!("  installed as   {}", d.install_name);
    }
    if d.kind.has_desktop_entry() && !d.extra {
        println!("  desktop entry  {}", yes_no(d.desktop));
    }
    if d.extra {
        println!("  additional     yes (download only)");
    }
    println!("  installed      {}", installed_text(d));
    if let Some(i) = &d.installed {
        for f in &i.files {
            println!("                 {}", tilde(f));
        }
    }
}

// ------------------------------------------------------------------ check

/// The apps `sel` names (every app when empty), as ids.
fn select(library: &Library, sel: &[String]) -> Result<Vec<String>> {
    if sel.is_empty() {
        return Ok(library.apps.iter().map(|a| a.id.clone()).collect());
    }
    let mut out = Vec::new();
    for s in sel {
        let id = find_app(library, s)?;
        if !out.contains(&id) {
            out.push(id);
        }
    }
    Ok(out)
}

/// Resolves every deployment of these apps, an app per thread.
fn resolve_all(ctx: &Ctx, ids: &[String]) -> Vec<(String, String, Result<Remote, String>)> {
    std::thread::scope(|s| {
        let handles: Vec<_> = ids
            .iter()
            .filter_map(|id| ctx.library.app(id))
            .map(|app| {
                let forge = ctx.forge(&app.source);
                s.spawn(move || {
                    app.deployments
                        .iter()
                        .map(|d| {
                            let r = forge
                                .resolve(&d.channel, &d.pattern)
                                .map_err(|e| format!("{e:#}"));
                            (app.id.clone(), d.id.clone(), r)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

fn check(args: &[String]) -> Result<u8> {
    let p = parse(args, &[], &["exit-code"])?;
    let ctx = Ctx::load();
    let ids = select(&ctx.library, &p.pos)?;
    let results = resolve_all(&ctx, &ids);
    let mut updates = 0;
    let mut failed = 0;
    let mut out = Vec::new();
    for (app_id, dep_id, r) in &results {
        let app = ctx.library.app(app_id).expect("selected");
        let d = app.deployments.iter().find(|d| d.id == *dep_id).expect("resolved");
        let installed = d.installed.as_ref();
        let update = match r {
            Ok(remote) => installed.is_none_or(|i| i.key != remote.key),
            Err(_) => false,
        };
        updates += usize::from(update);
        failed += usize::from(r.is_err());
        if p.flag("json") {
            out.push(serde_json::json!({
                "app": app.id,
                "name": app.name,
                "deployment": d.id,
                "label": d.label(),
                "installed": installed.map(|i| i.version.clone()),
                "available": r.as_ref().ok().map(|r| r.version.clone()),
                "file": r.as_ref().ok().map(|r| r.file_name.clone()),
                "update": update,
                "note": r.as_ref().ok().map(|r| r.note.clone()).filter(|n| !n.is_empty()),
                "error": r.as_ref().err(),
            }));
            continue;
        }
        let what = format!("{} · {}", app.name, d.label());
        let line = match (r, installed) {
            (Err(e), _) => format!("error: {}", e.lines().next().unwrap_or("")),
            (Ok(r), None) => format!("not installed; {} available ({})", r.version, r.file_name),
            (Ok(r), Some(i)) if update => format!("{} → {} ({})", i.version, r.version, r.file_name),
            (Ok(_), Some(i)) => format!("{} (up to date)", i.version),
        };
        println!("{what:<44} {line}");
        if let Ok(r) = r {
            if !r.note.is_empty() {
                println!("{:<44} note: {}", "", r.note);
            }
        }
    }
    if p.flag("json") {
        json(&out)?;
    } else if results.is_empty() {
        println!("No apps to check");
    } else {
        println!(
            "\n{}",
            match updates {
                0 if failed == results.len() => "Nothing could be checked".to_string(),
                0 if failed > 0 => format!("No updates found; {failed} could not be checked"),
                0 => "Everything is up to date".to_string(),
                1 => "1 update waiting: yoink update installs it".to_string(),
                n => format!("{n} updates waiting: yoink update installs them"),
            }
        );
    }
    Ok(if failed > 0 {
        1
    } else if updates > 0 && p.flag("exit-code") {
        UPDATES_AVAILABLE
    } else {
        0
    })
}

// ----------------------------------------------------------------- update

fn update_cmd(args: &[String]) -> Result<u8> {
    let p = parse(args, &[], &["force"])?;
    let (mut ctx, _lock) = Ctx::load_for(p.flag("dry-run"))?;
    let ids = select(&ctx.library, &p.pos)?;
    if ids.is_empty() {
        println!("No apps yet: add one with yoink add OWNER/REPO");
        return Ok(0);
    }
    update(&mut ctx, &ids, &p)
}

/// Prepares, shows and (once confirmed) applies the updates of these apps.
fn update(ctx: &mut Ctx, ids: &[String], p: &Parsed) -> Result<u8> {
    let force = p.flag("force");
    let dry = p.flag("dry-run");
    let mut progress = Progress::new(p.flag("quiet"));
    let mut failed: Vec<String> = Vec::new();
    let mut ready: Vec<Task> = Vec::new();
    let cancel = AtomicBool::new(false);
    let targets: Vec<(String, String)> = ids
        .iter()
        .filter_map(|id| ctx.library.app(id))
        .flat_map(|a| a.deployments.iter().map(|d| (a.id.clone(), d.id.clone())))
        .collect();
    // Icons that follow the repository's are kept in step, as a check in
    // the window does.
    if !dry {
        for id in ids {
            let Some(app) = ctx.library.app(id) else { continue };
            if !app.icon_auto || app.icon_source == IconSource::Custom {
                continue;
            }
            if let Ok(Some(icon)) = ctx.forge(&app.source).icon() {
                if ops::follow_icon(ctx.library.app_mut(id).expect("selected"), icon) {
                    ctx.library.save()?;
                }
            }
        }
    }
    for (app_id, dep_id) in targets {
        // A question answered prepares the deployment again (the download
        // is kept in the cache).
        loop {
            let app = ctx.library.app(&app_id).expect("selected").clone();
            let dep = app.deployments.iter().find(|d| d.id == dep_id).expect("selected").clone();
            let what = format!("{} · {}", app.name, dep.label());
            let forge = ctx.forge(&app.source);
            let pctx = PlanContext {
                dirs: &ctx.settings.dirs,
                library: &ctx.library,
            };
            let mut shown_download = false;
            let r = ops::prepare(
                forge.as_ref(),
                &pctx,
                &app,
                &dep,
                None,
                force,
                &cancel,
                &mut |step| match step {
                    Step::Checking => progress.transient(&format!("{what}: checking…")),
                    Step::Downloading(done, total) => {
                        if !shown_download {
                            shown_download = true;
                            if !progress.tty {
                                progress.line(&format!("{what}: downloading…"));
                            }
                        }
                        let pct = (done as f64 / total as f64 * 100.0).min(100.0);
                        progress.transient(&format!(
                            "{what}: downloading {pct:.0}% of {}",
                            human_size(total)
                        ));
                    }
                    Step::LookingInside => progress.transient(&format!("{what}: looking inside…")),
                },
            );
            progress.clear();
            match r {
                Ok(Prep::Ready(t)) => ready.push(*t),
                Ok(Prep::UpToDate) => {}
                Ok(Prep::NeedPick(pick)) => {
                    if dry || !interactive() {
                        failed.push(format!("{what}: {}", pick_help(&app, &pick)));
                    } else if answer_pick(&mut ctx.library, &app, &pick)? {
                        ctx.library.save()?;
                        continue;
                    } else {
                        failed.push(format!("{what}: skipped ({})", pick.title));
                    }
                }
                Err(e) => failed.push(format!("{what}: {e:#}")),
            }
            break;
        }
    }
    for f in &failed {
        eprintln!("yoink: {f}");
    }
    if ready.is_empty() {
        if failed.is_empty() {
            println!("Everything is up to date");
            return Ok(0);
        }
        return Ok(1);
    }
    print_plan(&ready);
    if dry {
        ready.iter().for_each(plan::discard_staging);
        println!("Dry run: nothing was changed");
        return Ok(u8::from(!failed.is_empty()));
    }
    if !confirm(p, "Apply this plan?")? {
        ready.iter().for_each(plan::discard_staging);
        println!("Nothing was changed");
        return Ok(1);
    }
    let errors = apply(ctx, ready, &mut progress)?;
    Ok(u8::from(!failed.is_empty() || errors > 0))
}

/// Applies tasks, records them in the library and saves it. Returns how
/// many failed.
fn apply(ctx: &mut Ctx, mut tasks: Vec<Task>, progress: &mut Progress) -> Result<usize> {
    // Yoink itself last, once everything else is in place.
    tasks.sort_by_key(|t| ctx.library.app(&t.app_id).is_some_and(|a| a.is_yoink()));
    let stops = ops::stop_dirs(&ctx.settings.dirs);
    let mut ok = 0;
    let mut errors = 0;
    let mut yoink_updated = None;
    for t in &tasks {
        progress.transient(&format!(
            "{} · {}: {}…",
            t.app_name,
            t.label,
            if t.removal { "removing" } else { "installing" }
        ));
        let (placed, r) = plan::apply(t, &stops);
        progress.clear();
        if r.is_ok() {
            plan::discard_staging(t);
        }
        let r = r.map_err(|e| format!("{e:#}"));
        let rec = ops::record(&mut ctx.library, t, placed, &r);
        if let Some(_exe) = rec.yoink_exe {
            yoink_updated = Some(t.to.clone());
        }
        // Each at once: what is in place stays known if this one is stopped
        // before the rest are done.
        ctx.library.save()?;
        match r {
            Ok(()) => ok += 1,
            Err(e) => {
                errors += 1;
                eprintln!("yoink: {}: {e}", t.app_name);
            }
        }
    }
    // Tell the desktop about new or removed entries and file types.
    crate::filetypes::Refresh::of(tasks.iter().flat_map(|t| t.touched())).run();
    if errors == 0 {
        println!("Done: {ok} item{}", if ok == 1 { "" } else { "s" });
    }
    if let Some(v) = yoink_updated {
        println!("Yoink {v} is installed: it runs from the next start");
    }
    Ok(errors)
}

fn print_plan(tasks: &[Task]) {
    let color = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    for t in tasks {
        for r in t.rows() {
            if r.tone == 0 {
                let line = format!("{}  ({})", r.text, r.detail);
                if color {
                    println!("\n\x1b[1m{line}\x1b[0m");
                } else {
                    println!("\n{line}");
                }
                continue;
            }
            let verb = format!("{:<8}", r.verb);
            let verb = match (color, r.tone) {
                (true, 4) => format!("\x1b[31m{verb}\x1b[0m"),
                (true, 8) => format!("\x1b[33m{verb}\x1b[0m"),
                (true, 2 | 3) => format!("\x1b[32m{verb}\x1b[0m"),
                _ => verb,
            };
            if r.detail.is_empty() {
                println!("  {verb} {}", r.text);
            } else {
                println!("  {verb} {}  ({})", r.text, r.detail);
            }
        }
    }
    println!();
}

/// What to do about a question when nobody can be asked.
fn pick_help(app: &App, pick: &Pick) -> String {
    let opts = pick.options.join(", ");
    if pick.vst2 {
        format!(
            "{}: run it from a terminal to pick, or yoink edit {} --deployment {} --vst2 GLOB (or --formats without vst2). Offered: {opts}",
            pick.title, app.id, pick.dep_id
        )
    } else {
        format!(
            "{}: run it from a terminal to pick, or yoink edit {} --deployment {} --inner GLOB. Offered: {opts}",
            pick.title, app.id, pick.dep_id
        )
    }
}

/// Asks a plan's question on the terminal; false when skipped.
fn answer_pick(library: &mut Library, app: &App, pick: &Pick) -> Result<bool> {
    eprintln!("\n{} ({}, {})", pick.title, app.name, pick.version);
    if !pick.detail.is_empty() {
        eprintln!("{}", pick.detail);
    }
    for (i, o) in pick.options.iter().enumerate() {
        eprintln!("  {:>2}. {o}", i + 1);
    }
    let prompt = if pick.multi {
        "Numbers, separated by spaces or commas (empty for none, s to skip): "
    } else {
        "Number (s to skip): "
    };
    loop {
        let a = ask(prompt)?;
        if a.eq_ignore_ascii_case("s") {
            return Ok(false);
        }
        let nums: Result<Vec<usize>, _> = a
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<usize>())
            .collect();
        let Ok(nums) = nums else {
            eprintln!("Type the numbers of the files");
            continue;
        };
        if nums.iter().any(|n| *n == 0 || *n > pick.options.len()) {
            eprintln!("Pick from 1 to {}", pick.options.len());
            continue;
        }
        if (!pick.multi && nums.len() != 1) || (pick.multi && nums.is_empty() && !pick.vst2) {
            eprintln!("Pick one");
            continue;
        }
        let chosen: Vec<&str> = nums.iter().map(|n| pick.options[n - 1].as_str()).collect();
        ops::apply_pick(library, pick, &chosen);
        return Ok(true);
    }
}

// ------------------------------------------------------------- add, edit

fn parse_kind(s: &str) -> Result<Kind> {
    Kind::ALL
        .into_iter()
        .find(|k| k.label().eq_ignore_ascii_case(s) || format!("{k:?}").eq_ignore_ascii_case(s))
        .ok_or_else(|| anyhow!("unknown kind {s}: appimage, binary, plugin or apk"))
}

/// The channel the options ask for, starting from `base`; None when they
/// do not mention one.
fn channel_from(p: &Parsed, base: Option<&Channel>) -> Result<Option<Channel>> {
    let mut ch = match p.value("channel") {
        Some(c) => Some(match c.to_ascii_lowercase().as_str() {
            "releases" | "release" => Channel::Releases { prerelease: false },
            "pre" | "prerelease" | "prereleases" | "pre-releases" => Channel::Releases { prerelease: true },
            a if a == "actions" || a.starts_with("actions:") => Channel::Actions {
                workflow: String::new(),
                branch: c.split_once(':').map(|(_, b)| b.to_string()).unwrap_or_default(),
            },
            _ => bail!("unknown channel {c}: releases, pre or actions"),
        }),
        None => None,
    };
    let (wf, br) = (p.value("workflow"), p.value("branch"));
    if wf.is_some() || br.is_some() {
        let mut c = ch.clone().or_else(|| base.cloned()).unwrap_or(Channel::Releases { prerelease: false });
        match &mut c {
            Channel::Actions { workflow, branch } => {
                if let Some(w) = wf {
                    *workflow = w.trim().to_string();
                }
                if let Some(b) = br {
                    *branch = b.trim().to_string();
                }
            }
            Channel::Releases { .. } => bail!("--workflow and --branch are for --channel actions"),
        }
        ch = Some(c);
    }
    Ok(ch)
}

/// Applies the deployment options other than the channel and the pattern.
fn dep_options(p: &Parsed, d: &mut Deployment) -> Result<()> {
    if let Some(k) = p.value("kind") {
        ops::set_kind(d, parse_kind(k)?);
    }
    if let Some(i) = p.value("inner") {
        d.inner = i.trim().to_string();
    }
    let vst2 = p.all("vst2");
    if !vst2.is_empty() {
        d.vst2 = vst2.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        d.formats.vst2 = true;
    }
    if let Some(f) = p.value("formats") {
        let list: Vec<String> = f.split(',').map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect();
        if let Some(bad) = list.iter().find(|s| !["vst2", "vst3", "lv2", "clap"].contains(&s.as_str())) {
            bail!("unknown plugin format {bad}: vst2, vst3, lv2 or clap");
        }
        let has = |n: &str| list.iter().any(|s| s == n);
        d.formats.vst2 = has("vst2");
        d.formats.vst3 = has("vst3");
        d.formats.lv2 = has("lv2");
        d.formats.clap = has("clap");
    }
    if let Some(n) = p.value("install-name") {
        d.install_name = n.trim().to_string();
    }
    if p.flag("desktop") && p.flag("no-desktop") {
        bail!("--desktop or --no-desktop, not both");
    }
    if p.flag("desktop") {
        d.desktop = true;
    }
    if p.flag("no-desktop") {
        d.desktop = false;
    }
    if p.flag("additional") && p.flag("no-additional") {
        bail!("--additional or --no-additional, not both");
    }
    if p.flag("additional") || p.flag("no-additional") {
        d.extra = p.flag("additional");
    }
    if d.desktop && !d.kind.has_desktop_entry() {
        d.desktop = false;
    }
    Ok(())
}

/// Points a deployment at `--pattern`, or at the likeliest file its channel
/// offers that no other deployment of the app takes. Returns the file it
/// matches now, if known.
fn choose_file(
    p: &Parsed,
    d: &mut Deployment,
    offer: Option<&Offer>,
    taken: &[String],
) -> Result<Option<String>> {
    let explicit_kind = p.value("kind").map(parse_kind).transpose()?;
    if let Some(pat) = p.value("pattern") {
        let pat = pat.trim().to_string();
        if pat.is_empty() {
            bail!("--pattern is empty");
        }
        let kind = explicit_kind.unwrap_or_else(|| detect::guess_kind(&pat));
        ops::set_file(d, pat.clone(), kind);
        let now = offer.and_then(|o| crate::pattern::best_match(&pat, &o.files, |f| &f.name));
        return Ok(now.map(|f| f.name.clone()));
    }
    let offer = offer.ok_or_else(|| anyhow!("could not see what {} offers: give the file with --pattern", d.channel.label()))?;
    let pick = if p.flag("additional") { ops::auto_pick_extra } else { ops::auto_pick };
    let Some(i) = pick(offer, taken) else {
        if offer.files.is_empty() {
            bail!("{} offers no files yet", d.channel.label());
        }
        bail!(
            "no file in {} looks like a build for this computer: give one with --pattern. Offered: {}",
            d.channel.label(),
            offer.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", ")
        );
    };
    let f = &offer.files[i];
    let pat = ops::pattern_for(offer, &d.channel, &f.name);
    ops::set_file(d, pat, explicit_kind.unwrap_or_else(|| detect::guess_kind(&f.name)));
    Ok(Some(f.name.clone()))
}

/// The image `--icon` names: a file, or a web address.
fn read_icon(path: &str) -> Result<(Vec<u8>, &'static str)> {
    if path.contains("://") {
        return forge::fetch_icon(path).with_context(|| format!("fetching {path}"));
    }
    let bytes = std::fs::read(path).with_context(|| format!("reading {path}"))?;
    let ext = forge::image_ext(&bytes).ok_or_else(|| anyhow!("{path} is not a PNG, JPEG or SVG image"))?;
    Ok((bytes, ext))
}

const ADD_VALUES: &[&str] = &["name", "icon", "group"];
const ADD_FLAGS: &[&str] = &["again", "install", "force"];

fn add(args: &[String]) -> Result<u8> {
    let values = [DEP_VALUES, ADD_VALUES].concat();
    let flags = [DEP_FLAGS, ADD_FLAGS].concat();
    let p = parse(args, &values, &flags)?;
    let [repo] = p.pos.as_slice() else { bail!("add needs one OWNER/REPO") };
    let source = Source::parse(repo).ok_or_else(|| anyhow!("{repo} is not a GitHub repository: type owner/name or its URL"))?;
    if p.flag("additional") {
        bail!("an app's first deployment can't be an additional download: add the app, then yoink edit APP --new-deployment --additional");
    }
    let custom_icon = p.value("icon").map(read_icon).transpose()?;
    let lock = CliLock::take()?;
    let mut ctx = Ctx::load_locked(&lock);
    if let Some(existing) = ctx.library.apps.iter().find(|a| a.source.same(&source)) {
        if !p.flag("again") {
            bail!(
                "{} is already in the list as {} ({}): yoink edit {} --new-deployment adds another deployment, --again adds it twice",
                source.label(),
                existing.name,
                existing.id,
                existing.id
            );
        }
    }
    let mut progress = Progress::new(p.flag("quiet"));
    progress.transient(&format!("Looking up {}…", source.label()));
    let forge = ctx.forge(&source);
    let info = forge.info().with_context(|| format!("looking up {}", source.label()));
    progress.clear();
    let info = info?;
    let wanted = channel_from(&p, None)?;
    let mut offers: Vec<(Channel, Result<Offer>)> = match &wanted {
        Some(c) => vec![(c.clone(), forge.offer(c))],
        None => ops::first_offers(forge.as_ref()),
    };
    // Releases if they offer files, else Actions.
    let channel = wanted.clone().unwrap_or_else(|| {
        offers
            .iter()
            .find(|(_, o)| o.as_ref().is_ok_and(|o| !o.files.is_empty()))
            .map(|(c, _)| c.clone())
            .unwrap_or(Channel::Releases { prerelease: false })
    });
    let offer = offers.iter_mut().find(|(c, _)| *c == channel).map(|(_, o)| o);
    let offer = match offer {
        Some(Ok(o)) => Some(o.clone()),
        Some(Err(e)) if !p.has("pattern") => return Err(anyhow!("{e:#}").context(format!("listing {}", channel.label()))),
        _ => None,
    };
    let mut d = Deployment::new("1".into(), channel, Kind::Binary, String::new());
    let now = choose_file(&p, &mut d, offer.as_ref(), &[])?;
    dep_options(&p, &mut d)?;
    let name = p.value("name").map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| {
        if info.name.is_empty() {
            match &source {
                Source::Github { repo, .. } => repo.clone(),
            }
        } else {
            info.name.clone()
        }
    });
    let id = ctx.library.new_id(&source);
    let mut app = App {
        id: id.clone(),
        name,
        source: source.clone(),
        icon: None,
        icon_source: IconSource::None,
        // Follow the repository's icon unless one is picked by hand.
        icon_auto: custom_icon.is_none(),
        description: info.description.clone(),
        group: ctx.library.group_name(p.value("group").unwrap_or("")),
        deployments: vec![d],
    };
    let icon = match custom_icon {
        Some((bytes, ext)) => Some((bytes, ext, IconSource::Custom)),
        None => forge.icon().ok().flatten().map(|i| (i.bytes, i.ext, i.source)),
    };
    if let Some((bytes, ext, src)) = icon {
        match ops::save_icon(&app.id, None, &bytes, ext) {
            Ok(file) => {
                app.icon = Some(file);
                app.icon_source = src;
            }
            Err(e) => log::warn!("could not save the icon: {e:#}"),
        }
    }
    ctx.library.apps.push(app.clone());
    ctx.library.save()?;
    let d = &app.deployments[0];
    println!("Added {} ({}) from {}", app.name, app.id, source.label());
    println!("  {}: {}", d.label(), d.pattern);
    if let Some(f) = now {
        println!("  matches {f} now");
    }
    if p.flag("install") {
        return update(&mut ctx, &[id], &p);
    }
    Ok(0)
}

fn edit(args: &[String]) -> Result<u8> {
    let values = [DEP_VALUES, &["name", "icon", "group", "deployment"]].concat();
    let flags = [DEP_FLAGS, &["new-deployment", "follow-repo-icon", "no-follow-repo-icon"]].concat();
    let p = parse(args, &values, &flags)?;
    let [sel] = p.pos.as_slice() else { bail!("edit needs one APP") };
    if p.flag("new-deployment") && p.has("deployment") {
        bail!("--deployment or --new-deployment, not both");
    }
    if p.flag("follow-repo-icon") && (p.flag("no-follow-repo-icon") || p.has("icon")) {
        bail!("--follow-repo-icon goes with neither --icon nor --no-follow-repo-icon");
    }
    let custom_icon = p.value("icon").map(read_icon).transpose()?;
    let lock = CliLock::take()?;
    let mut ctx = Ctx::load_locked(&lock);
    let id = find_app(&ctx.library, sel)?;
    let mut app = ctx.library.app(&id).expect("found").clone();
    let mut changed = false;

    if let Some(n) = p.value("name") {
        let n = n.trim();
        if n.is_empty() {
            bail!("--name is empty");
        }
        app.name = n.to_string();
        changed = true;
    }
    if let Some(g) = p.value("group") {
        app.group = ctx.library.group_name(g);
        changed = true;
    }
    // Its file is written last, once the other options turned out right.
    let mut icon = None;
    if let Some((bytes, ext)) = custom_icon {
        icon = Some((bytes, ext, IconSource::Custom));
        app.icon_auto = false;
        changed = true;
    }
    if p.flag("no-follow-repo-icon") {
        app.icon_auto = false;
        changed = true;
    }
    if p.flag("follow-repo-icon") {
        app.icon_auto = true;
        match ctx.forge(&app.source).icon()? {
            Some(i) => icon = Some((i.bytes, i.ext, i.source)),
            None => eprintln!("yoink: the repository has no icon, and its owner no avatar"),
        }
        changed = true;
    }

    let dep_change = DEP_VALUES.iter().any(|v| p.has(v)) || DEP_FLAGS.iter().any(|f| p.flag(f));
    let mut shown_dep = None;
    if p.flag("new-deployment") {
        let base = app.deployments.first().map(|d| d.channel.clone());
        let channel = channel_from(&p, base.as_ref())?.or(base).unwrap_or(Channel::Releases { prerelease: false });
        let offer = if p.has("pattern") {
            None
        } else {
            Some(ctx.forge(&app.source).offer(&channel).with_context(|| format!("listing {}", channel.label()))?)
        };
        let mut d = Deployment::new(app.next_deployment_id(), channel, Kind::Binary, String::new());
        let taken: Vec<String> = app.deployments.iter().map(|d| d.pattern.clone()).collect();
        let now = choose_file(&p, &mut d, offer.as_ref(), &taken)?;
        dep_options(&p, &mut d)?;
        if let Some(f) = now {
            println!("Deployment {} matches {f} now", d.id);
        }
        shown_dep = Some(d.id.clone());
        app.deployments.push(d);
        changed = true;
    } else if dep_change {
        let dep_id = find_dep(&app, &p)?.id.clone();
        let d = app.deployments.iter_mut().find(|d| d.id == dep_id).expect("found");
        if let Some(c) = channel_from(&p, Some(&d.channel))? {
            if c != d.channel && !p.has("pattern") {
                eprintln!("yoink: the channel changed but the pattern did not: check it matches with yoink check {}", app.id);
            }
            d.channel = c;
        }
        if p.has("pattern") {
            let now = choose_file(&p, d, None, &[])?;
            debug_assert!(now.is_none());
        }
        dep_options(&p, d)?;
        shown_dep = Some(dep_id);
        changed = true;
    }
    if p.flag("additional") && app.deployments.iter().all(|d| d.extra) {
        bail!("one deployment of {} has to be the app itself, not an additional download", app.name);
    }
    if !changed {
        bail!("nothing to change (see yoink --help for edit's options)");
    }
    if let Some((bytes, ext, source)) = icon {
        app.icon = Some(ops::save_icon(&app.id, app.icon.as_deref(), &bytes, ext)?);
        app.icon_source = source;
    }
    *ctx.library.app_mut(&id).expect("found") = app.clone();
    ctx.library.save()?;
    match shown_dep.and_then(|id| app.deployments.iter().find(|d| d.id == id)) {
        Some(d) => {
            println!("Changed {} ({})", app.name, app.id);
            print_dep(d);
        }
        None => println!("Changed {} ({})", app.name, app.id),
    }
    Ok(0)
}

// ----------------------------------------------------------------- remove

fn remove(args: &[String]) -> Result<u8> {
    let p = parse(args, &["deployment"], &["keep-files"])?;
    let [sel] = p.pos.as_slice() else { bail!("remove needs one APP") };
    let (mut ctx, _lock) = Ctx::load_for(p.flag("dry-run"))?;
    let id = find_app(&ctx.library, sel)?;
    let app = ctx.library.app(&id).expect("found").clone();
    let dep = match p.value("deployment") {
        Some(_) => {
            let d = find_dep(&app, &p)?;
            if app.deployments.len() == 1 {
                bail!("{} has only this deployment: remove the app instead (without --deployment)", app.name);
            }
            Some(d.id.clone())
        }
        None => None,
    };
    let what = match &dep {
        Some(d) => format!("deployment {d} of {}", app.name),
        None => app.name.clone(),
    };
    let forget = |library: &mut Library| match &dep {
        Some(d) => {
            if let Some(a) = library.app_mut(&id) {
                a.deployments.retain(|x| x.id != *d);
                a.settle_extras();
            }
        }
        None => ops::drop_app(library, &id),
    };
    if p.flag("keep-files") {
        if p.flag("dry-run") {
            println!("Dry run: would stop managing {what}, leaving its files");
            return Ok(0);
        }
        forget(&mut ctx.library);
        ctx.library.save()?;
        println!("{what} is no longer managed; its files stay");
        return Ok(0);
    }
    let task = plan::removal(&ctx.library, &app, dep.as_deref());
    let deletes = task.actions.iter().any(|a| matches!(a, plan::Action::Delete { .. }));
    print_plan(std::slice::from_ref(&task));
    if p.flag("dry-run") {
        println!("Dry run: nothing was changed");
        return Ok(0);
    }
    if deletes && !confirm(&p, &format!("Delete these and remove {what}?"))? {
        println!("Nothing was changed");
        return Ok(1);
    }
    if !deletes && !confirm(&p, &format!("Remove {what}?"))? {
        println!("Nothing was changed");
        return Ok(1);
    }
    let mut progress = Progress::new(p.flag("quiet"));
    let errors = apply(&mut ctx, vec![task], &mut progress)?;
    if errors > 0 {
        return Ok(1);
    }
    forget(&mut ctx.library);
    ctx.library.save()?;
    println!("Removed {what}");
    Ok(0)
}

// ---------------------------------------------------------------- options

const THEMES: &[&str] = &[
    "Iris", "Ember", "Abyss", "Phosphor", "Synthwave", "Gold Leaf", "Aurora", "Blood Moon", "Glacier", "Graphite",
    "Oxide",
];

/// The options that are not folders: name, what it is.
const FLAGS: &[(&str, &str)] = &[
    ("app-subdirs", "keep each app's package in a subfolder of its own"),
    ("check-on-startup", "check for updates when the window opens"),
    ("parallel-downloads", "download up to 3 apps at once when updating several (in the window)"),
    ("hover-opens", "open Options by resting the mouse on the window's edge"),
    ("native-wayland", "run the window on Wayland natively"),
    ("single-instance", "a second start brings the open window forward"),
    ("theme", "the window's look"),
];

fn flag_slot<'a>(s: &'a mut Settings, key: &str) -> Option<&'a mut bool> {
    Some(match key {
        "app-subdirs" => &mut s.dirs.app_subdirs,
        "check-on-startup" => &mut s.check_on_startup,
        "parallel-downloads" => &mut s.parallel_downloads,
        "hover-opens" => &mut s.hover_opens,
        "native-wayland" => &mut s.native_wayland,
        "single-instance" => &mut s.single_instance,
        _ => return None,
    })
}

fn option_value(s: &Settings, key: &str) -> Option<String> {
    if DIR_INFO.iter().any(|d| d.0 == key) {
        return Some(s.dirs.get(key).to_string());
    }
    if key == "theme" {
        return Some(s.theme.clone());
    }
    let mut s = s.clone();
    flag_slot(&mut s, key).map(|b| b.to_string())
}

fn parse_bool(v: &str) -> Result<bool> {
    match v.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Ok(true),
        "false" | "no" | "off" | "0" => Ok(false),
        _ => bail!("{v} is not true or false"),
    }
}

fn options(args: &[String]) -> Result<u8> {
    let p = parse(args, &[], &[])?;
    match p.pos.as_slice() {
        [] => {
            let s = Settings::load();
            if p.flag("json") {
                let mut m = serde_json::Map::new();
                for key in DIR_INFO.iter().map(|d| d.0).chain(FLAGS.iter().map(|f| f.0)) {
                    let v = option_value(&s, key).unwrap_or_default();
                    let v = match v.as_str() {
                        "true" => serde_json::Value::Bool(true),
                        "false" => serde_json::Value::Bool(false),
                        _ => serde_json::Value::String(v),
                    };
                    m.insert(key.to_string(), v);
                }
                return json(&m);
            }
            println!("Folders:");
            for (id, label, _) in DIR_INFO {
                let v = s.dirs.get(id);
                let v = if v.is_empty() { format!("({})", s.dirs.when_empty(id).replace("Not set", "not set")) } else { v.to_string() };
                println!("  {id:<18} {v:<40} {label}");
            }
            println!("Other:");
            for (key, what) in FLAGS {
                println!("  {key:<18} {:<40} {what}", option_value(&s, key).unwrap_or_default());
            }
            Ok(0)
        }
        [key] => {
            let v = option_value(&Settings::load(), key).ok_or_else(|| unknown_option(key))?;
            println!("{v}");
            Ok(0)
        }
        [key, value] => {
            let _lock = CliLock::take()?;
            let mut s = Settings::load();
            let key = key.as_str();
            if DIR_INFO.iter().any(|d| d.0 == key) {
                crate::config::check_dir(value)?;
                s.dirs.set(key, value.trim().to_string());
            } else if key == "theme" {
                let t = THEMES
                    .iter()
                    .find(|t| t.eq_ignore_ascii_case(value.trim()))
                    .ok_or_else(|| anyhow!("unknown theme {value}: {}", THEMES.join(", ")))?;
                s.theme = t.to_string();
            } else if let Some(slot) = flag_slot(&mut s, key) {
                *slot = parse_bool(value)?;
            } else {
                return Err(unknown_option(key));
            }
            s.save()?;
            if key == "share" {
                match crate::plasma::follow(&s.dirs) {
                    Ok(Some(path)) => println!("Updated {} (from the next login)", tilde(&path)),
                    Ok(None) => {}
                    Err(e) => eprintln!("yoink: could not update the Plasma script: {e:#}"),
                }
            }
            println!("{key} = {}", option_value(&s, key).unwrap_or_default());
            Ok(0)
        }
        _ => bail!("options takes at most KEY and VALUE"),
    }
}

fn unknown_option(key: &str) -> anyhow::Error {
    let keys: Vec<&str> = DIR_INFO.iter().map(|d| d.0).chain(FLAGS.iter().map(|f| f.0)).collect();
    anyhow!("unknown option {key}: {}", keys.join(", "))
}

// ------------------------------------------------------------------ token

fn token(args: &[String]) -> Result<u8> {
    let p = parse(args, &[], &[])?;
    match p.pos.first().map(String::as_str).unwrap_or("status") {
        "status" => match secret::load() {
            None => {
                println!("No token: 60 requests an hour, and no Actions downloads");
                Ok(0)
            }
            Some((t, store)) => {
                println!("Stored in {}", store_name(&store));
                report_token(&t);
                Ok(0)
            }
        },
        "set" => {
            if std::io::stdin().is_terminal() {
                eprint!("Paste the token and press Enter: ");
                std::io::stderr().flush()?;
            }
            let mut t = String::new();
            std::io::stdin().lock().read_line(&mut t)?;
            let t = t.trim();
            if t.is_empty() {
                bail!("no token given (it is read from stdin: yoink token set < file)");
            }
            let store = secret::save(t)?;
            println!("Saved in {}", store_name(&store));
            report_token(t);
            Ok(0)
        }
        "clear" => {
            secret::clear();
            println!("Token removed");
            Ok(0)
        }
        other => bail!("unknown token command {other}: status, set or clear"),
    }
}

fn store_name(store: &secret::Store) -> String {
    match store {
        secret::Store::Keyring => "the desktop's keyring".into(),
        secret::Store::File => tilde(&crate::config::config_dir().join("token")),
    }
}

fn report_token(t: &str) {
    let c = secret::check(t);
    println!("{}", c.note);
    if let Some(w) = c.warning {
        println!("Warning: {}", w.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn parses_options() {
        let p = parse(&args("a --name=x -y --vst2 one --vst2 two b -- --c"), &["name", "vst2"], &[]).unwrap();
        assert_eq!(p.pos, vec!["a", "b", "--c"]);
        assert_eq!(p.value("name"), Some("x"));
        assert_eq!(p.all("vst2"), vec!["one", "two"]);
        assert!(p.flag("yes"));
        assert!(parse(&args("--nope"), &[], &[]).is_err());
        assert!(parse(&args("--name"), &["name"], &[]).is_err());
        assert!(parse(&args("--yes=1"), &[], &[]).is_err());
    }

    #[test]
    fn channels() {
        let p = parse(&args("--channel actions:dev --workflow ci.yml"), DEP_VALUES, DEP_FLAGS).unwrap();
        assert_eq!(
            channel_from(&p, None).unwrap(),
            Some(Channel::Actions {
                workflow: "ci.yml".into(),
                branch: "dev".into()
            })
        );
        let p = parse(&args("--channel pre"), DEP_VALUES, DEP_FLAGS).unwrap();
        assert_eq!(channel_from(&p, None).unwrap(), Some(Channel::Releases { prerelease: true }));
        let p = parse(&args("--branch x"), DEP_VALUES, DEP_FLAGS).unwrap();
        assert!(channel_from(&p, Some(&Channel::Releases { prerelease: false })).is_err());
        let p = parse(&args(""), DEP_VALUES, DEP_FLAGS).unwrap();
        assert_eq!(channel_from(&p, None).unwrap(), None);
    }

    #[test]
    fn deployment_options() {
        let mut d = Deployment::new("1".into(), Channel::Releases { prerelease: false }, Kind::AppImage, "a*".into());
        let p = parse(&args("--kind plugin --formats vst3,clap --desktop"), DEP_VALUES, DEP_FLAGS).unwrap();
        dep_options(&p, &mut d).unwrap();
        assert_eq!(d.kind, Kind::Plugin);
        assert!(!d.formats.vst2 && d.formats.vst3 && !d.formats.lv2 && d.formats.clap);
        // Plugins have no desktop entry.
        assert!(!d.desktop);
        let p = parse(&args("--formats vst4"), DEP_VALUES, DEP_FLAGS).unwrap();
        assert!(dep_options(&p, &mut d).is_err());
    }

    #[test]
    fn finds_apps() {
        let mk = |id: &str, name: &str, repo: &str| App {
            id: id.into(),
            name: name.into(),
            source: Source::parse(repo).unwrap(),
            icon: None,
            icon_source: IconSource::None,
            icon_auto: false,
            description: String::new(),
            group: String::new(),
            deployments: Vec::new(),
        };
        let lib = Library {
            apps: vec![mk("a-b", "Bee", "a/b"), mk("c-d", "Dee", "c/d"), mk("c-d-2", "Dee", "c/d")],
        };
        assert_eq!(find_app(&lib, "a-b").unwrap(), "a-b");
        assert_eq!(find_app(&lib, "bee").unwrap(), "a-b");
        // The repository's name alone.
        assert_eq!(find_app(&lib, "B").unwrap(), "a-b");
        assert!(find_app(&lib, "d").is_err());
        assert_eq!(find_app(&lib, "https://github.com/A/B").unwrap(), "a-b");
        assert!(find_app(&lib, "Dee").is_err());
        assert_eq!(find_app(&lib, "c-d-2").unwrap(), "c-d-2");
        assert!(find_app(&lib, "zzz").is_err());
    }

    #[test]
    fn dates() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_700_000_000), "2023-11-14");
    }

    #[test]
    fn kinds() {
        assert_eq!(parse_kind("AppImage").unwrap(), Kind::AppImage);
        assert_eq!(parse_kind("apk").unwrap(), Kind::Apk);
        assert!(parse_kind("deb").is_err());
    }
}
