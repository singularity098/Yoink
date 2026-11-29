//! Reading inside an AppImage (its squashfs image) without running it: the
//! desktop entry at its root, its icon, and the file types it defines.

use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use backhand::{FilesystemReader, InnerNode};

use crate::archive::appimage_offset;
use crate::forge::image_ext;

#[derive(Default)]
pub struct AppImageInfo {
    /// The desktop entry's file name and text.
    pub desktop: Option<(String, String)>,
    /// The icon's bytes and type (png or svg).
    pub icon: Option<(Vec<u8>, &'static str)>,
    /// The file types it defines (`usr/share/mime/packages`) and their
    /// icons (`usr/share/icons/hicolor/*/mimetypes`).
    pub file_types: crate::filetypes::FileTypes,
}

pub fn read(path: &Path) -> anyhow::Result<AppImageInfo> {
    let offset = appimage_offset(path)?;
    let file = BufReader::new(std::fs::File::open(path)?);
    let fs = FilesystemReader::from_reader_with_offset(file, offset)
        .map_err(|e| anyhow::anyhow!("reading the AppImage's image: {e}"))?;

    let norm = |p: &Path| -> PathBuf {
        PathBuf::from(p.to_string_lossy().trim_start_matches('/'))
    };
    let find = |want: &Path| fs.files().find(|n| norm(&n.fullpath) == want);
    let read_file = |want: &Path, limit: u64| -> Option<Vec<u8>> {
        // Follow links (.DirIcon usually is one) a few times.
        let mut want = want.to_path_buf();
        for _ in 0..6 {
            let node = find(&want)?;
            match &node.inner {
                InnerNode::File(f) => {
                    let mut out = Vec::new();
                    fs.file(f).reader().take(limit).read_to_end(&mut out).ok()?;
                    return Some(out);
                }
                InnerNode::Symlink(l) => {
                    let target = &l.link;
                    want = if target.is_absolute() {
                        norm(target)
                    } else {
                        let base = want.parent().unwrap_or(Path::new("")).join(target);
                        normalize(&base)?
                    };
                }
                _ => return None,
            }
        }
        None
    };

    let mut info = AppImageInfo::default();
    // The desktop entry sits at the root.
    let desktop_name = fs
        .files()
        .map(|n| norm(&n.fullpath))
        .find(|p| p.components().count() == 1 && p.to_string_lossy().ends_with(".desktop"));
    let mut icon_name = None;
    if let Some(name) = desktop_name {
        if let Some(bytes) = read_file(&name, 256 * 1024) {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            icon_name = crate::desktop::field(&text, "Icon");
            info.desktop = Some((name.to_string_lossy().into_owned(), text));
        }
    }

    let mut try_icon = |p: &Path| -> bool {
        if let Some(bytes) = read_file(p, 4 << 20) {
            if let Some(ext) = image_ext(&bytes).filter(|e| *e != "jpg") {
                info.icon = Some((bytes, ext));
                return true;
            }
        }
        false
    };
    // A scalable icon first (it stays sharp at any size), then `.DirIcon`
    // (often a PNG), then the named icon at the root and in the icon theme
    // inside, largest first.
    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut themed: Vec<PathBuf> = Vec::new();
    if let Some(icon) = &icon_name {
        themed = fs
            .files()
            .map(|n| norm(&n.fullpath))
            .filter(|p| {
                let s = p.to_string_lossy();
                s.contains("icons/hicolor/")
                    && (s.ends_with(&format!("/{icon}.svg")) || s.ends_with(&format!("/{icon}.png")))
            })
            .collect();
        themed.sort_by_key(|p| std::cmp::Reverse(icon_rank(p)));
        candidates.push(PathBuf::from(format!("{icon}.svg")));
        candidates.extend(themed.iter().filter(|p| p.extension().is_some_and(|e| e == "svg")).cloned());
    }
    candidates.push(PathBuf::from(".DirIcon"));
    if let Some(icon) = &icon_name {
        candidates.push(PathBuf::from(format!("{icon}.png")));
        candidates.extend(themed.into_iter().filter(|p| p.extension().is_some_and(|e| e == "png")));
    }
    for p in candidates {
        if try_icon(&p) {
            break;
        }
    }

    let paths: Vec<PathBuf> = fs.files().map(|n| norm(&n.fullpath)).collect();
    let ft = &mut info.file_types;
    for p in &paths {
        if p.parent() == Some(Path::new("usr/share/mime/packages")) && p.extension().is_some_and(|e| e == "xml") {
            if let Some(bytes) = read_file(p, 1 << 20).filter(|b| crate::filetypes::is_definition(b)) {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                ft.definitions.push((name, bytes));
            }
        }
    }
    for icon in ft.icon_names() {
        let mut found: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        for p in &paths {
            let Ok(rel) = p.strip_prefix("usr/share/icons/hicolor") else { continue };
            let in_mimetypes = rel.parent().and_then(Path::file_name).is_some_and(|n| n == "mimetypes");
            if !in_mimetypes || p.file_stem().is_none_or(|s| s.to_string_lossy() != icon.as_str()) {
                continue;
            }
            if let Some(bytes) = read_file(p, 4 << 20) {
                if let Some(dest) = crate::filetypes::icon_dest(&icon, &bytes) {
                    if !found.iter().any(|(d, _)| *d == dest) {
                        found.push((dest, bytes));
                    }
                }
            }
        }
        ft.icons.extend(crate::filetypes::best_icons(found));
    }
    Ok(info)
}

fn icon_rank(p: &Path) -> u32 {
    let s = p.to_string_lossy();
    if s.contains("scalable") {
        return 10_000;
    }
    s.split('/')
        .find_map(|part| part.split_once('x').and_then(|(w, _)| w.parse::<u32>().ok()))
        .unwrap_or(0)
}

fn normalize(p: &Path) -> Option<PathBuf> {
    let mut out: Vec<String> = Vec::new();
    for c in p.components() {
        match c {
            std::path::Component::Normal(n) => out.push(n.to_string_lossy().into_owned()),
            std::path::Component::ParentDir => {
                out.pop()?;
            }
            _ => {}
        }
    }
    Some(out.iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_icons() {
        assert!(icon_rank(Path::new("usr/share/icons/hicolor/256x256/apps/a.png"))
            > icon_rank(Path::new("usr/share/icons/hicolor/48x48/apps/a.png")));
        assert!(icon_rank(Path::new("usr/share/icons/hicolor/scalable/apps/a.svg"))
            > icon_rank(Path::new("usr/share/icons/hicolor/512x512/apps/a.png")));
    }
}
