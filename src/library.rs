//! The apps Yoink manages (`~/.local/share/yoink/library.json`): where each
//! comes from, its deployments, and what each deployment last installed.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::config::{data_dir, write_atomic};

/// Yoink's own repository: added like any app, it keeps Yoink up to date.
pub const YOINK_OWNER: &str = "singularity098";
pub const YOINK_REPO: &str = "Yoink";

/// Where an app's files are published. Only GitHub for now; other forges
/// (or plain URLs) become further variants.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Source {
    Github { owner: String, repo: String },
}

impl Source {
    /// Whether it is the same repository: GitHub ignores case in names.
    pub fn same(&self, other: &Source) -> bool {
        self.label().eq_ignore_ascii_case(&other.label())
    }

    pub fn label(&self) -> String {
        match self {
            Source::Github { owner, repo } => format!("{owner}/{repo}"),
        }
    }

    pub fn web_url(&self) -> String {
        match self {
            Source::Github { owner, repo } => format!("https://github.com/{owner}/{repo}"),
        }
    }

    /// `owner/repo`, `github.com/owner/repo` or a GitHub URL (with or
    /// without `.git` and anything after the repository).
    pub fn parse(text: &str) -> Option<Source> {
        // What follows the path of a page's address (`?tab=readme`, `#usage`).
        let mut s = text.split(['?', '#']).next()?.trim();
        for prefix in ["https://", "http://", "ssh://", "git@"] {
            s = strip_prefix_ci(s, prefix);
        }
        for prefix in ["www.github.com/", "github.com/", "github.com:"] {
            s = strip_prefix_ci(s, prefix);
        }
        let mut parts = s.split('/');
        let owner = parts.next()?.trim();
        let repo = parts.next()?.trim();
        let repo = repo.strip_suffix(".git").unwrap_or(repo);
        let ok = |p: &str, more: &[char]| {
            !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(&c))
        };
        // No dots in an owner's name: another site's address has one there.
        if !ok(owner, &['-', '_']) || !ok(repo, &['-', '_', '.']) || matches!(repo, "." | "..") {
            return None;
        }
        Some(Source::Github {
            owner: owner.to_string(),
            repo: repo.to_string(),
        })
    }
}

/// `s` without `prefix`, whatever its case (as in an address).
fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> &'a str {
    match s.get(..prefix.len()) {
        Some(p) if p.eq_ignore_ascii_case(prefix) => &s[prefix.len()..],
        _ => s,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Channel {
    /// The Releases section: the newest release (or pre-release, if asked).
    Releases {
        #[serde(default)]
        prerelease: bool,
    },
    /// Builds from the Actions section: the newest run of `workflow` (its
    /// file name; empty for any) on `branch` (empty for the default one).
    Actions {
        #[serde(default)]
        workflow: String,
        #[serde(default)]
        branch: String,
    },
}

impl Channel {
    pub fn label(&self) -> String {
        match self {
            Channel::Releases { prerelease: false } => "Releases".into(),
            Channel::Releases { prerelease: true } => "Releases + pre-releases".into(),
            Channel::Actions { workflow, branch } => {
                let mut s = "Actions".to_string();
                if !workflow.is_empty() {
                    s += &format!(" · {workflow}");
                }
                if !branch.is_empty() {
                    s += &format!(" · {branch}");
                }
                s
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    AppImage,
    Binary,
    Plugin,
    Apk,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::AppImage, Kind::Binary, Kind::Plugin, Kind::Apk];

    /// Whether a .desktop file can be written for it (and is, by default).
    pub fn has_desktop_entry(self) -> bool {
        matches!(self, Kind::AppImage | Kind::Binary)
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::AppImage => "AppImage",
            Kind::Binary => "Binary",
            Kind::Plugin => "Plugin",
            Kind::Apk => "APK",
        }
    }

    pub fn index(self) -> usize {
        Kind::ALL.iter().position(|k| *k == self).unwrap_or(0)
    }
}

/// Which plugin formats a plugin deployment delivers.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Formats {
    pub vst2: bool,
    pub vst3: bool,
    pub lv2: bool,
    pub clap: bool,
}

impl Default for Formats {
    fn default() -> Self {
        Formats {
            vst2: true,
            vst3: true,
            lv2: true,
            clap: true,
        }
    }
}

/// How the list is split into sections: the setting's value, the label.
pub const GROUPINGS: &[(&str, &str)] = &[
    ("group", "My groups"),
    ("developer", "Developer"),
    ("none", "Not grouped"),
];

/// A section of the grouped list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// Tells it from the others, whatever the case of its name.
    pub key: String,
    /// As shown (empty: the apps in no group).
    pub name: String,
    pub start: usize,
    pub len: usize,
}

/// What a deployment last installed.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Installed {
    /// What identifies the build (release tag and asset, or run and
    /// artifact): a different key upstream is an update.
    pub key: String,
    /// The version as shown.
    pub version: String,
    /// Every file and folder it put in place; the next version's deployment
    /// removes those it does not put back, and removing the app removes them.
    pub files: Vec<PathBuf>,
    /// Seconds since 1970.
    pub when: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Deployment {
    pub id: String,
    pub channel: Channel,
    pub kind: Kind,
    /// The release asset or Actions artifact to download (a glob).
    pub pattern: String,
    /// The file used inside the package when it holds several candidates
    /// (the AppImage, the APK, the executable), a glob of its path.
    #[serde(default)]
    pub inner: String,
    /// The VST2 files picked inside a plugin package (globs of their paths);
    /// VST2 plugins are plain .so files, so they are picked by hand.
    #[serde(default)]
    pub vst2: Vec<String>,
    #[serde(default)]
    pub formats: Formats,
    /// The name of the executable in the bin folder (empty: its own name).
    #[serde(default)]
    pub install_name: String,
    /// Write a .desktop file (AppImages and binaries).
    #[serde(default)]
    pub desktop: bool,
    /// An additional download: only saved, never installed, and shown as an
    /// icon by the app's name, not as a line of its card (see
    /// `App::is_extra`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub extra: bool,
    #[serde(default)]
    pub installed: Option<Installed>,
}

impl Deployment {
    pub fn new(id: String, channel: Channel, kind: Kind, pattern: String) -> Deployment {
        Deployment {
            id,
            channel,
            kind,
            pattern,
            inner: String::new(),
            vst2: Vec::new(),
            formats: Formats::default(),
            install_name: String::new(),
            desktop: kind.has_desktop_entry(),
            extra: false,
            installed: None,
        }
    }

    pub fn label(&self) -> String {
        format!("{} · {}", self.kind.label(), self.channel.label())
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum IconSource {
    #[default]
    None,
    /// The repository owner's avatar.
    Avatar,
    /// An icon file found in the repository.
    Repo,
    /// The icon inside the AppImage.
    AppImage,
    /// Picked by hand: never replaced.
    Custom,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub source: Source,
    /// The icon file's name in Yoink's icons folder.
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub icon_source: IconSource,
    /// Keep the icon in step with the repository's: fetched again at every
    /// check and replaced when it changed (never a custom one).
    #[serde(default)]
    pub icon_auto: bool,
    #[serde(default)]
    pub description: String,
    /// The group the user put it in (empty: none).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    pub deployments: Vec<Deployment>,
}

impl App {
    /// A file-name friendly form of the name: `My App` → `my-app`.
    pub fn slug(&self) -> String {
        slug(&self.name)
    }

    /// Whether this is Yoink itself (its own repository): updating it
    /// replaces the running executable, and a restart runs the new version.
    pub fn is_yoink(&self) -> bool {
        match &self.source {
            Source::Github { owner, repo } => {
                owner.eq_ignore_ascii_case(YOINK_OWNER) && repo.eq_ignore_ascii_case(YOINK_REPO)
            }
        }
    }

    pub fn icon_path(&self) -> Option<PathBuf> {
        self.icon.as_ref().map(|f| icons_dir().join(f))
    }

    /// Whether `d` is an additional download. A card always has a line: when
    /// every deployment is marked as one, the first counts as the app.
    pub fn is_extra(&self, d: &Deployment) -> bool {
        d.extra && (self.deployments.iter().any(|x| !x.extra) || self.deployments.first().is_some_and(|f| f.id != d.id))
    }

    /// Unmarks the additional download that counts as the app, once its
    /// other deployments are gone.
    pub fn settle_extras(&mut self) {
        if self.deployments.iter().all(|d| d.extra) {
            if let Some(d) = self.deployments.first_mut() {
                d.extra = false;
            }
        }
    }

    pub fn next_deployment_id(&self) -> String {
        let n = self
            .deployments
            .iter()
            .filter_map(|d| d.id.parse::<u32>().ok())
            .max()
            .unwrap_or(0);
        (n + 1).to_string()
    }
}

/// Whether two names are the same group's: case makes no difference.
pub fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "app".into()
    } else {
        out
    }
}

pub fn icons_dir() -> PathBuf {
    data_dir().join("icons")
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Library {
    pub apps: Vec<App>,
}

impl Library {
    fn path() -> PathBuf {
        data_dir().join("library.json")
    }

    pub fn load() -> Library {
        let path = Self::path();
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                // Never overwrite a library that could not be read.
                let backup = path.with_extension("json.unreadable");
                let _ = std::fs::copy(&path, &backup);
                log::error!(
                    "{}: {e}; a copy was kept as {}",
                    path.display(),
                    backup.display()
                );
                Library::default()
            }),
            Err(_) => Library::default(),
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let text = serde_json::to_string_pretty(self)?;
        write_atomic(&Self::path(), text.as_bytes())
    }

    pub fn app(&self, id: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.id == id)
    }

    pub fn app_mut(&mut self, id: &str) -> Option<&mut App> {
        self.apps.iter_mut().find(|a| a.id == id)
    }

    /// The user's groups, by name.
    pub fn groups(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for a in &self.apps {
            if !a.group.is_empty() && !out.iter().any(|g| same_name(g, &a.group)) {
                out.push(a.group.clone());
            }
        }
        out.sort_by_key(|g| g.to_lowercase());
        out
    }

    /// A group's name as typed, or as an existing group spells it.
    pub fn group_name(&self, typed: &str) -> String {
        let typed = typed.split_whitespace().collect::<Vec<_>>().join(" ");
        self.groups().into_iter().find(|g| same_name(g, &typed)).unwrap_or(typed)
    }

    /// Makes the group `name` hold exactly the apps `members`. `old` is the
    /// name it had (empty: a new group); its other apps are left without one.
    pub fn set_group(&mut self, old: &str, name: &str, members: &[String]) {
        for a in &mut self.apps {
            if members.contains(&a.id) {
                a.group = name.to_string();
            } else if !old.is_empty() && same_name(&a.group, old) {
                a.group.clear();
            }
        }
    }

    /// Splits the sorted list into sections (see `GROUPINGS`), by name, the
    /// apps in no group last; each keeps the order given. No sections: the
    /// list is not split (there are no groups, say).
    pub fn sections(&self, by: &str, order: &[usize]) -> (Vec<usize>, Vec<Section>) {
        let name = |i: usize| match by {
            "group" => self.apps[i].group.as_str(),
            "developer" => match &self.apps[i].source {
                Source::Github { owner, .. } => owner.as_str(),
            },
            _ => "",
        };
        let mut sorted = order.to_vec();
        sorted.sort_by_key(|&i| (name(i).is_empty(), name(i).to_lowercase()));
        let mut out: Vec<Section> = Vec::new();
        for (at, &i) in sorted.iter().enumerate() {
            let key = format!("{by}:{}", name(i).to_lowercase());
            match out.last_mut() {
                Some(s) if s.key == key => s.len += 1,
                _ => out.push(Section { key, name: name(i).to_string(), start: at, len: 1 }),
            }
        }
        if out.iter().all(|s| s.name.is_empty()) {
            out.clear();
        }
        (sorted, out)
    }

    /// A new app id from the source: `owner-repo`, numbered if taken.
    pub fn new_id(&self, source: &Source) -> String {
        let base = slug(&source.label());
        let mut id = base.clone();
        let mut n = 2;
        while self.app(&id).is_some() {
            id = format!("{base}-{n}");
            n += 1;
        }
        id
    }

    /// Another deployment that installed `path` too: not the one given
    /// (with `dep` None, none of that app's).
    pub fn other_owner(&self, path: &std::path::Path, app: &str, dep: Option<&str>) -> Option<(&App, &Deployment)> {
        self.apps
            .iter()
            .flat_map(|a| a.deployments.iter().map(move |d| (a, d)))
            .filter(|(a, d)| a.id != app || dep.is_some_and(|id| id != d.id))
            .find(|(_, d)| d.installed.as_ref().is_some_and(|i| i.files.iter().any(|f| f == path)))
    }

    /// The app and deployment that installed `path`, if any.
    pub fn owner_of(&self, path: &std::path::Path) -> Option<(&App, &Deployment)> {
        self.apps.iter().find_map(|a| {
            a.deployments.iter().find_map(|d| {
                d.installed
                    .as_ref()
                    .filter(|i| i.files.iter().any(|f| f == path))
                    .map(|_| (a, d))
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sources() {
        let want = Some(Source::Github {
            owner: "singularity098".into(),
            repo: "Chippy".into(),
        });
        assert_eq!(Source::parse("singularity098/Chippy"), want);
        assert_eq!(Source::parse("https://github.com/singularity098/Chippy"), want);
        assert_eq!(Source::parse("github.com/singularity098/Chippy.git"), want);
        assert_eq!(
            Source::parse("https://github.com/singularity098/Chippy/releases/tag/v1"),
            want
        );
        assert_eq!(Source::parse("git@github.com:singularity098/Chippy.git"), want);
        assert_eq!(Source::parse("https://github.com/singularity098/Chippy?tab=readme-ov-file"), want);
        assert_eq!(Source::parse("https://github.com/singularity098/Chippy/#usage"), want);
        assert_eq!(Source::parse("HTTPS://GitHub.com/singularity098/Chippy/"), want);
        assert_eq!(Source::parse("ssh://git@github.com/singularity098/Chippy.git"), want);
        assert_eq!(Source::parse("https://gitlab.com/foo/bar"), None);
        assert_eq!(Source::parse("a/.."), None);
        assert!(Source::parse("A/B").unwrap().same(&Source::parse("a/b").unwrap()));
        assert_eq!(Source::parse("nope"), None);
        assert_eq!(Source::parse("a b/c"), None);
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("My App"), "my-app");
        assert_eq!(slug("Surge XT (Nightly)"), "surge-xt-nightly");
        assert_eq!(slug("!!"), "app");
    }

    #[test]
    fn groups() {
        let app = |id: &str, repo: &str, group: &str| App {
            id: id.into(),
            name: id.into(),
            source: Source::parse(repo).unwrap(),
            icon: None,
            icon_source: IconSource::None,
            icon_auto: false,
            description: String::new(),
            group: group.into(),
            deployments: Vec::new(),
        };
        let mut lib = Library {
            apps: vec![app("a", "Zed/a", ""), app("b", "acme/b", "Audio tools"), app("c", "zed/c", "Art"), app("d", "acme/d", "Audio tools")],
        };
        assert_eq!(lib.groups(), ["Art", "Audio tools"]);
        assert_eq!(lib.group_name("  AUDIO   tools "), "Audio tools");
        assert_eq!(lib.group_name("New"), "New");
        // The order given is kept within each; those in no group come last.
        let (order, s) = lib.sections("group", &[3, 2, 1, 0]);
        assert_eq!(order, [2, 3, 1, 0]);
        let shown: Vec<_> = s.iter().map(|s| (s.name.as_str(), s.start, s.len)).collect();
        assert_eq!(shown, [("Art", 0, 1), ("Audio tools", 1, 2), ("", 3, 1)]);
        let (order, s) = lib.sections("developer", &[0, 1, 2, 3]);
        assert_eq!(order, [1, 3, 0, 2]);
        assert_eq!(s.len(), 2);
        assert_eq!(lib.sections("none", &[1, 0, 2, 3]), (vec![1, 0, 2, 3], vec![]));
        // Renamed, with one app out and another in.
        lib.set_group("Audio tools", "Sound", &["b".into(), "a".into()]);
        let now: Vec<_> = lib.apps.iter().map(|a| a.group.as_str()).collect();
        assert_eq!(now, ["Sound", "Sound", "Art", ""]);
        lib.set_group("sound", "", &[]);
        assert_eq!(lib.groups(), ["Art"]);
        // No groups: the list is not split.
        lib.set_group("Art", "", &[]);
        assert!(lib.sections("group", &[0, 1, 2, 3]).1.is_empty());
    }

    #[test]
    fn library_round_trip() {
        let mut d = Deployment::new(
            "1".into(),
            Channel::Actions {
                workflow: "ci.yml".into(),
                branch: String::new(),
            },
            Kind::Plugin,
            "*.zip".into(),
        );
        d.installed = Some(Installed {
            key: "k".into(),
            version: "v".into(),
            files: vec!["/a".into()],
            when: 1,
        });
        let lib = Library {
            apps: vec![App {
                id: "x".into(),
                name: "X".into(),
                source: Source::parse("a/b").unwrap(),
                icon: None,
                icon_source: IconSource::None,
                icon_auto: false,
                description: String::new(),
                group: "Tools".into(),
                deployments: vec![d],
            }],
        };
        let text = serde_json::to_string(&lib).unwrap();
        let back: Library = serde_json::from_str(&text).unwrap();
        assert_eq!(lib, back);
        assert!(back.owner_of(std::path::Path::new("/a")).is_some());
    }

    #[test]
    fn additional_downloads() {
        let dep = |id: &str, extra| Deployment {
            extra,
            ..Deployment::new(id.into(), Channel::Releases { prerelease: false }, Kind::Apk, "*.apk".into())
        };
        let mut app = App {
            id: "x".into(),
            name: "X".into(),
            source: Source::parse("a/b").unwrap(),
            icon: None,
            icon_source: IconSource::None,
            icon_auto: false,
            description: String::new(),
            group: String::new(),
            deployments: vec![dep("1", true), dep("2", false), dep("3", true)],
        };
        let extras = |a: &App| a.deployments.iter().filter(|d| a.is_extra(d)).map(|d| d.id.clone()).collect::<Vec<_>>();
        assert_eq!(extras(&app), ["1", "3"]);
        // The app's own deployment gone: the first takes its place.
        app.deployments.remove(1);
        assert_eq!(extras(&app), ["3"]);
        app.settle_extras();
        assert!(!app.deployments[0].extra && app.deployments[1].extra);
        // A library from before there were any, and one without any.
        let text = serde_json::to_string(&app.deployments[0]).unwrap();
        assert!(!text.contains("extra"));
        assert_eq!(serde_json::from_str::<Deployment>(&text).unwrap(), app.deployments[0]);
    }
}
