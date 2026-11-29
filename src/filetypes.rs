//! File types (MIME types) a package defines, so the desktop knows its
//! files and offers the app for them.
//!
//! A package defines its file types in a shared-mime-info file (an XML
//! `<mime-info>` document, `mime/packages/<name>.xml` in an install
//! prefix), and its desktop entry's `MimeType=` line says which of them the
//! app opens. Yoink copies the definitions to `<share>/mime/packages`, and
//! each type's icon (named after the type, `application-x-foo.svg`, or as
//! the definition says) to `<share>/icons/hicolor/<size>/mimetypes`. Then,
//! after applying a plan, it rebuilds what the desktop reads:
//! `update-mime-database` for the types, `update-desktop-database` for the
//! entries, and KDE's `kbuildsycoca6` (or 5), so Dolphin and the file
//! dialogs know them at once.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The namespace every shared-mime-info file declares.
const NAMESPACE: &str = "http://www.freedesktop.org/standards/shared-mime-info";

/// Whether `bytes` is a shared-mime-info file.
pub fn is_definition(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    head.contains("<mime-info") && head.contains(NAMESPACE)
}

/// Whether the file at `path` is a shared-mime-info file.
pub fn is_definition_file(path: &Path) -> bool {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(4096).read_to_end(&mut head))
        .is_ok()
        && is_definition(&head)
}

/// The types a definition file defines, each with the name of its icon:
/// the one its `<icon name=…>` gives, else the type with `/` as `-`
/// (`application/x-foo` → `application-x-foo`), as the specification says.
pub fn types_in(xml: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<mime-type") {
        rest = &rest[i + "<mime-type".len()..];
        let Some(tag_end) = rest.find('>') else { break };
        let Some(ty) = attribute(&rest[..tag_end], "type") else { continue };
        let self_closing = rest[..tag_end].ends_with('/');
        let body = if self_closing {
            ""
        } else {
            &rest[..rest.find("</mime-type>").unwrap_or(rest.len())]
        };
        let icon = body
            .find("<icon")
            .and_then(|j| {
                let tag = &body[j + "<icon".len()..];
                attribute(&tag[..tag.find('>').unwrap_or(tag.len())], "name")
            })
            .unwrap_or_else(|| ty.replace('/', "-"));
        out.push((ty, icon));
    }
    out
}

/// An attribute's value in the inside of a tag.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    while let Some(i) = rest.find(name) {
        let before_ok = i == 0 || rest.as_bytes()[i - 1].is_ascii_whitespace();
        let after = rest[i + name.len()..].trim_start();
        rest = &rest[i + name.len()..];
        if !before_ok {
            continue;
        }
        let Some(after) = after.strip_prefix('=') else { continue };
        let after = after.trim_start();
        let quote = after.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let value = &after[1..];
        let end = value.find(quote)?;
        let value = value[..end].trim();
        return (!value.is_empty()).then(|| value.to_string());
    }
    None
}

/// The file types a package brings: definition files and the types' icons.
#[derive(Debug, Default, Clone)]
pub struct FileTypes {
    /// Each definition file's name and contents.
    pub definitions: Vec<(String, Vec<u8>)>,
    /// Each icon's path below `hicolor/` (`scalable/mimetypes/x.svg`) and
    /// its contents.
    pub icons: Vec<(PathBuf, Vec<u8>)>,
}

impl FileTypes {
    pub fn is_empty(&self) -> bool {
        self.definitions.is_empty()
    }

    /// The icon names the definitions call for.
    pub fn icon_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for (_, xml) in &self.definitions {
            for (_, icon) in types_in(&String::from_utf8_lossy(xml)) {
                if !names.contains(&icon) {
                    names.push(icon);
                }
            }
        }
        names
    }

    /// Every type defined.
    pub fn types(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (_, xml) in &self.definitions {
            for (ty, _) in types_in(&String::from_utf8_lossy(xml)) {
                if !out.contains(&ty) {
                    out.push(ty);
                }
            }
        }
        out
    }
}

/// The file types in an unpacked package: its definition files, and an
/// image named after each type's icon (anywhere in the package; an SVG
/// first).
pub fn from_package(root: &Path, definitions: &[PathBuf], images: &[PathBuf]) -> FileTypes {
    let mut ft = FileTypes::default();
    for rel in definitions {
        let Ok(bytes) = std::fs::read(root.join(rel)) else { continue };
        let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !name.is_empty() && !ft.definitions.iter().any(|(n, _)| *n == name) {
            ft.definitions.push((name, bytes));
        }
    }
    for icon in ft.icon_names() {
        let mut found: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        for rel in images {
            if rel.file_stem().is_none_or(|s| s.to_string_lossy() != icon.as_str()) {
                continue;
            }
            let Ok(bytes) = std::fs::read(root.join(rel)) else { continue };
            if let Some(dest) = icon_dest(&icon, &bytes) {
                if !found.iter().any(|(d, _)| *d == dest) {
                    found.push((dest, bytes));
                }
            }
        }
        ft.icons.extend(best_icons(found));
    }
    ft
}

/// The icons to install of those found for one type: a scalable one is
/// enough; sized ones only without it.
pub fn best_icons(mut found: Vec<(PathBuf, Vec<u8>)>) -> Vec<(PathBuf, Vec<u8>)> {
    match found.iter().position(|(d, _)| d.starts_with("scalable")) {
        Some(svg) => vec![found.swap_remove(svg)],
        None => found,
    }
}

/// Where an icon file goes below `hicolor/`: an SVG in `scalable`, a
/// square PNG in the folder of its size.
pub fn icon_dest(icon: &str, bytes: &[u8]) -> Option<PathBuf> {
    match crate::forge::image_ext(bytes)? {
        "svg" => Some(PathBuf::from(format!("scalable/mimetypes/{icon}.svg"))),
        "png" => {
            let (w, h) = png_size(bytes)?;
            (w == h && w > 0).then(|| PathBuf::from(format!("{w}x{h}/mimetypes/{icon}.png")))
        }
        _ => None,
    }
}

fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((w, h))
}

/// Where the file types go: the definitions folder and the icon theme
/// folder, below the share folder.
pub fn definitions_dir(share: &Path) -> PathBuf {
    share.join("mime/packages")
}

pub fn hicolor_dir(share: &Path) -> PathBuf {
    share.join("icons/hicolor")
}

fn on_path(tool: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(tool).is_file()))
}

/// Whether the desktop can be told about new file types here.
pub fn can_register() -> bool {
    on_path("update-mime-database")
}

/// What has to be rebuilt after files have been put in place or deleted.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Refresh {
    /// `mime` folders whose `packages` changed.
    pub mime: Vec<PathBuf>,
    /// Folders whose desktop entries changed.
    pub applications: Vec<PathBuf>,
    /// `hicolor` folders whose icons changed.
    pub hicolor: Vec<PathBuf>,
}

impl Refresh {
    pub fn of<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Refresh {
        let mut r = Refresh::default();
        let add = |v: &mut Vec<PathBuf>, p: &Path| {
            if !v.iter().any(|x| x == p) {
                v.push(p.to_path_buf());
            }
        };
        for p in paths {
            let name = |p: Option<&Path>| p.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
            if p.extension().is_some_and(|e| e == "xml") && name(p.parent()).as_deref() == Some("packages") {
                let mime = p.parent().and_then(Path::parent);
                if let Some(mime) = mime.filter(|m| name(Some(m)).as_deref() == Some("mime")) {
                    add(&mut r.mime, mime);
                }
            }
            if p.extension().is_some_and(|e| e == "desktop") {
                if let Some(dir) = p.parent() {
                    add(&mut r.applications, dir);
                }
            }
            if let Some(hicolor) = p.ancestors().find(|a| a.file_name().is_some_and(|n| n == "hicolor")) {
                if name(hicolor.parent()).as_deref() == Some("icons") {
                    add(&mut r.hicolor, hicolor);
                }
            }
        }
        r
    }

    pub fn is_empty(&self) -> bool {
        self.mime.is_empty() && self.applications.is_empty() && self.hicolor.is_empty()
    }

    /// Rebuilds the desktop's caches. Tools that are missing are skipped;
    /// a desktop rebuilds most of them itself sooner or later.
    pub fn run(&self) {
        if self.is_empty() {
            return;
        }
        for mime in &self.mime {
            run("update-mime-database", &[mime.as_os_str()]);
        }
        for dir in &self.applications {
            if dir.is_dir() {
                run("update-desktop-database", &["-q".as_ref(), dir.as_os_str()]);
            }
        }
        for hicolor in &self.hicolor {
            // Qt and GTK skip a theme folder's icon-theme.cache once the
            // folder is newer than it, and see the new icons.
            if let Ok(f) = std::fs::File::open(hicolor) {
                let _ = f.set_modified(std::time::SystemTime::now());
            }
            if hicolor.join("icon-theme.cache").is_file() {
                run("gtk-update-icon-cache", &["-q".as_ref(), "-f".as_ref(), "-t".as_ref(), hicolor.as_os_str()]);
            }
        }
        // KDE keeps its own index of apps and types (sycoca).
        if let Some(tool) = ["kbuildsycoca6", "kbuildsycoca5"].into_iter().find(|t| on_path(t)) {
            run(tool, &[]);
        }
    }
}

fn run(tool: &str, args: &[&std::ffi::OsStr]) {
    if !on_path(tool) {
        log::info!("{tool} is not installed; skipped");
        return;
    }
    match Command::new(tool).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output() {
        Ok(o) if o.status.success() => log::info!("ran {tool}"),
        Ok(o) => log::warn!("{tool} failed: {}", String::from_utf8_lossy(&o.stderr).trim()),
        Err(e) => log::warn!("could not run {tool}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-guitar-pro">
    <comment>Guitar Pro tablature</comment>
    <glob pattern="*.gp5"/>
  </mime-type>
  <mime-type type='application/vnd.recordare.musicxml'>
    <comment>MusicXML</comment>
    <icon name="musicxml-file"/>
  </mime-type>
  <mime-type type="text/x-empty"/>
</mime-info>
"#;

    #[test]
    fn reads_types_and_icons() {
        assert!(is_definition(XML.as_bytes()));
        assert!(!is_definition(b"<?xml version=\"1.0\"?><svg/>"));
        assert_eq!(
            types_in(XML),
            vec![
                ("application/x-guitar-pro".to_string(), "application-x-guitar-pro".to_string()),
                ("application/vnd.recordare.musicxml".to_string(), "musicxml-file".to_string()),
                ("text/x-empty".to_string(), "text-x-empty".to_string()),
            ]
        );
    }

    #[test]
    fn finds_a_packages_file_types() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        std::fs::create_dir_all(r.join("pkg/mimetypes")).unwrap();
        std::fs::write(r.join("pkg/tool.xml"), XML).unwrap();
        std::fs::write(r.join("pkg/mimetypes/application-x-guitar-pro.svg"), "<svg/>").unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(48u32.to_be_bytes());
        png.extend(48u32.to_be_bytes());
        std::fs::write(r.join("pkg/musicxml-file.png"), &png).unwrap();
        std::fs::write(r.join("pkg/unrelated.svg"), "<svg/>").unwrap();
        let ft = from_package(
            r,
            &[PathBuf::from("pkg/tool.xml")],
            &[
                PathBuf::from("pkg/mimetypes/application-x-guitar-pro.svg"),
                PathBuf::from("pkg/musicxml-file.png"),
                PathBuf::from("pkg/unrelated.svg"),
            ],
        );
        assert_eq!(ft.definitions.len(), 1);
        assert_eq!(ft.definitions[0].0, "tool.xml");
        let dests: Vec<_> = ft.icons.iter().map(|(d, _)| d.clone()).collect();
        assert_eq!(
            dests,
            vec![
                PathBuf::from("scalable/mimetypes/application-x-guitar-pro.svg"),
                PathBuf::from("48x48/mimetypes/musicxml-file.png"),
            ]
        );
    }

    #[test]
    fn works_out_what_to_rebuild() {
        let r = Refresh::of([
            Path::new("/h/.local/share/mime/packages/tool.xml"),
            Path::new("/h/.local/share/applications/tool.desktop"),
            Path::new("/h/.local/share/icons/hicolor/scalable/mimetypes/a.svg"),
            Path::new("/h/.local/share/icons/tool-1234abcd.svg"),
            Path::new("/h/.local/bin/tool"),
            Path::new("/h/packages/tool.xml"),
        ]);
        assert_eq!(r.mime, vec![PathBuf::from("/h/.local/share/mime")]);
        assert_eq!(r.applications, vec![PathBuf::from("/h/.local/share/applications")]);
        assert_eq!(r.hicolor, vec![PathBuf::from("/h/.local/share/icons/hicolor")]);
        assert!(Refresh::of([Path::new("/h/.local/bin/tool")]).is_empty());
    }
}
