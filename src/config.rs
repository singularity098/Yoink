//! Settings (`~/.config/yoink/settings.toml`) and where Yoink keeps its
//! own files. `YOINK_HOME` moves all of them below one folder (tests, or a
//! second setup).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The folders packages are deployed to. Each is a path as typed (`~`
/// allowed); empty means not set.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Dirs {
    pub appimage: String,
    pub bin: String,
    pub lib: String,
    /// Where apps that need the files they came with are kept, a folder
    /// each; empty for `yoink/` in the lib folder.
    pub apps: String,
    pub share: String,
    pub package: String,
    pub vst2: String,
    pub vst3: String,
    pub lv2: String,
    pub clap: String,
    pub apk: String,
    /// Each app's files in a subfolder of its own (the packages folder).
    pub app_subdirs: bool,
}

impl Default for Dirs {
    fn default() -> Self {
        Dirs {
            appimage: "~/Applications".into(),
            bin: "~/.local/bin".into(),
            lib: "~/.local/lib".into(),
            apps: String::new(),
            share: "~/.local/share".into(),
            package: "~/.local/share/yoink/packages".into(),
            vst2: "~/.vst".into(),
            vst3: "~/.vst3".into(),
            lv2: "~/.lv2".into(),
            clap: "~/.clap".into(),
            apk: String::new(),
            app_subdirs: true,
        }
    }
}

/// Every folder setting: id, label, what it is for.
pub const DIR_INFO: &[(&str, &str, &str)] = &[
    ("appimage", "AppImages", "AppImages are delivered here."),
    ("bin", "Executables (bin)", "Single executables, and the bin/ of packages laid out as bin, lib, share."),
    ("lib", "Libraries (lib)", "The lib/ of packages laid out as bin, lib, share."),
    ("apps", "App files", "Apps that come with libraries or models, a folder each."),
    (
        "share",
        "Shared data (share)",
        "The share/ of packages laid out as bin, lib, share, and where desktop entries (applications/), icons (icons/) and file types (mime/) are written.",
    ),
    ("package", "Packages", "The archives that binaries and plugins came in are kept here, and additional downloads are saved here."),
    ("vst3", "VST3 plugins", "Where .vst3 bundles go."),
    ("lv2", "LV2 plugins", "Where .lv2 bundles go."),
    ("clap", "CLAP plugins", "Where .clap plugins go."),
    ("vst2", "VST2 plugins", "Where the VST2 .so files you pick go."),
    ("apk", "Android APKs", "APKs are saved here, for syncing to your phone."),
];

impl Dirs {
    pub fn get(&self, id: &str) -> &str {
        match id {
            "appimage" => &self.appimage,
            "bin" => &self.bin,
            "lib" => &self.lib,
            "apps" => &self.apps,
            "share" => &self.share,
            "package" => &self.package,
            "vst2" => &self.vst2,
            "vst3" => &self.vst3,
            "lv2" => &self.lv2,
            "clap" => &self.clap,
            "apk" => &self.apk,
            _ => "",
        }
    }

    pub fn set(&mut self, id: &str, value: String) {
        let slot = match id {
            "appimage" => &mut self.appimage,
            "bin" => &mut self.bin,
            "lib" => &mut self.lib,
            "apps" => &mut self.apps,
            "share" => &mut self.share,
            "package" => &mut self.package,
            "vst2" => &mut self.vst2,
            "vst3" => &mut self.vst3,
            "lv2" => &mut self.lv2,
            "clap" => &mut self.clap,
            "apk" => &mut self.apk,
            _ => return,
        };
        *slot = value;
    }

    /// The folder for `id`, expanded, or an error naming the setting.
    pub fn path(&self, id: &str) -> anyhow::Result<PathBuf> {
        let raw = self.get(id).trim();
        if raw.is_empty() {
            let label = DIR_INFO
                .iter()
                .find(|d| d.0 == id)
                .map(|d| d.1)
                .unwrap_or(id);
            anyhow::bail!("the {label} folder is not set (Options)");
        }
        check_dir(raw)?;
        Ok(expand(raw))
    }

    /// Where apps that need the files they came with are kept: the folder
    /// set for them, else `yoink/` in the lib folder (which has other
    /// programs' folders too).
    pub fn apps(&self) -> anyhow::Result<PathBuf> {
        if self.apps.trim().is_empty() {
            Ok(self.path("lib")?.join("yoink"))
        } else {
            self.path("apps")
        }
    }

    /// What a folder left empty means, to show in its place.
    pub fn when_empty(&self, id: &str) -> String {
        match id {
            "apps" => self.apps().map(|p| tilde(&p)).unwrap_or_else(|_| "Not set".into()),
            _ => "Not set".into(),
        }
    }

    /// Where desktop entries are written: `applications/` in the share
    /// folder, the only place desktops look for them.
    pub fn desktop(&self) -> anyhow::Result<PathBuf> {
        Ok(self.path("share")?.join("applications"))
    }

    /// Where the icons of desktop entries are written: `icons/` in the
    /// share folder.
    pub fn icons(&self) -> anyhow::Result<PathBuf> {
        Ok(self.path("share")?.join("icons"))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub dirs: Dirs,
    pub theme: String,
    pub check_on_startup: bool,
    /// Download up to three apps at once when updating several.
    pub parallel_downloads: bool,
    /// A panel opens when the mouse rests on the window's edge.
    pub hover_opens: bool,
    pub native_wayland: bool,
    /// Starting Yoink again brings the window already open to the front
    /// rather than opening a second one.
    pub single_instance: bool,
    pub width: f32,
    pub height: f32,
    /// Where the window's top left corner was (physical pixels), when not
    /// maximized. Unset on native Wayland, where windows cannot place
    /// themselves.
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub maximized: bool,
    /// The order of the app list: added, name, updated, updates, repo.
    pub sort: String,
    pub sort_reversed: bool,
    /// How the list is split into sections: group, developer, none.
    pub group_by: String,
    /// The sections folded away, by key.
    pub collapsed: Vec<String>,
    /// The fingerprint of the token whose (read-only) access warning was
    /// dismissed; another token warns again.
    pub token_warning_dismissed: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            dirs: Dirs::default(),
            theme: "Iris".into(),
            check_on_startup: true,
            parallel_downloads: false,
            hover_opens: false,
            native_wayland: false,
            single_instance: true,
            width: 1100.0,
            height: 760.0,
            x: None,
            y: None,
            maximized: false,
            sort: "added".into(),
            sort_reversed: false,
            group_by: "group".into(),
            collapsed: Vec::new(),
            token_warning_dismissed: String::new(),
        }
    }
}

impl Settings {
    pub fn load() -> Settings {
        let path = config_dir().join("settings.toml");
        match std::fs::read_to_string(&path) {
            Ok(s) => toml::from_str(&s).unwrap_or_else(|e| {
                // The next save writes the defaults over it.
                let backup = path.with_extension("toml.unreadable");
                let _ = std::fs::copy(&path, &backup);
                log::warn!(
                    "{}: {e}; using the defaults (a copy was kept as {})",
                    path.display(),
                    backup.display()
                );
                Settings::default()
            }),
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let text = toml::to_string_pretty(self)?;
        write_atomic(&config_dir().join("settings.toml"), text.as_bytes())
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn yoink_home() -> Option<PathBuf> {
    std::env::var_os("YOINK_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(fallback))
}

pub fn config_dir() -> PathBuf {
    yoink_home()
        .map(|h| h.join("config"))
        .unwrap_or_else(|| xdg("XDG_CONFIG_HOME", ".config").join("yoink"))
}

pub fn data_dir() -> PathBuf {
    yoink_home()
        .map(|h| h.join("data"))
        .unwrap_or_else(|| xdg("XDG_DATA_HOME", ".local/share").join("yoink"))
}

pub fn cache_dir() -> PathBuf {
    yoink_home()
        .map(|h| h.join("cache"))
        .unwrap_or_else(|| xdg("XDG_CACHE_HOME", ".cache").join("yoink"))
}

/// `~` and `~/…` become the home folder; `$HOME` too.
pub fn expand(path: &str) -> PathBuf {
    let path = path.trim();
    if path == "~" || path == "$HOME" {
        return home();
    }
    if let Some(rest) = path.strip_prefix("~/") {
        return home().join(rest);
    }
    if let Some(rest) = path.strip_prefix("$HOME/") {
        return home().join(rest);
    }
    PathBuf::from(path)
}

/// Refuses a folder that would depend on where Yoink was started from.
pub fn check_dir(path: &str) -> anyhow::Result<()> {
    if !path.trim().is_empty() && !expand(path).is_absolute() {
        anyhow::bail!("{} is not a full path: start it with / or ~/", path.trim());
    }
    Ok(())
}

/// The path with the home folder shown as `~`.
pub fn tilde(path: &Path) -> String {
    let h = home();
    match path.strip_prefix(&h) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) if h != Path::new("/") => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

/// Writes through a temporary file beside `path`, so a crash never leaves
/// half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("yoink-tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_home() {
        let h = home();
        assert_eq!(expand("~"), h);
        assert_eq!(expand("$HOME"), h);
        assert_eq!(expand("$HOME/x"), h.join("x"));
        assert!(check_dir("~/x").is_ok() && check_dir("/x").is_ok() && check_dir("").is_ok());
        assert!(check_dir("bin").is_err() && check_dir("./bin").is_err());
        assert_eq!(expand("~/x/y"), h.join("x/y"));
        assert_eq!(expand("/opt/x"), PathBuf::from("/opt/x"));
        assert_eq!(tilde(&h.join("a")), "~/a");
    }

    #[test]
    fn settings_round_trip() {
        let s = Settings::default();
        let t = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&t).unwrap();
        assert_eq!(s, back);
        // Missing fields take their defaults.
        let partial: Settings = toml::from_str("theme = \"Ember\"\n[dirs]\nbin = \"/b\"\n").unwrap();
        assert_eq!(partial.theme, "Ember");
        assert_eq!(partial.dirs.bin, "/b");
        assert_eq!(partial.dirs.lib, Dirs::default().lib);
        // Folders that are no longer settings are ignored.
        let old: Settings = toml::from_str("[dirs]\ndesktop = \"/d/applications\"\nicons = \"/i\"\n").unwrap();
        assert_eq!(old.dirs, Dirs::default());
    }

    #[test]
    fn app_files_default_to_the_lib_folder() {
        let mut d = Dirs { lib: "/l".into(), ..Dirs::default() };
        assert_eq!(d.apps().unwrap(), PathBuf::from("/l/yoink"));
        assert_eq!(d.when_empty("apps"), "/l/yoink");
        d.set("apps", "/sync/apps".into());
        assert_eq!(d.apps().unwrap(), PathBuf::from("/sync/apps"));
        d.set("apps", "sync".into());
        assert!(d.apps().is_err());
    }

    #[test]
    fn unset_dir_is_an_error() {
        let d = Dirs::default();
        let e = d.path("apk").unwrap_err().to_string();
        assert!(e.contains("Android APKs"), "{e}");
    }
}
