//! What is in a package once unpacked (AppImages, APKs, executables,
//! plugin bundles, a bin/lib/share layout), and guessing a deployment's
//! kind and file from file names.

use std::path::{Path, PathBuf};

use crate::archive::{sniff, FileType};
use crate::library::Kind;

/// What an unpacked package holds, as paths relative to its root.
#[derive(Debug, Default, Clone)]
pub struct Contents {
    pub appimages: Vec<PathBuf>,
    pub apks: Vec<PathBuf>,
    /// ELF executables (not libraries); if there are none, scripts (files
    /// starting with `#!`), as some apps ship a launcher script instead.
    pub executables: Vec<PathBuf>,
    /// Scripts, until `scan` knows whether they count as the executables.
    scripts: Vec<PathBuf>,
    pub vst3: Vec<PathBuf>,
    pub lv2: Vec<PathBuf>,
    pub clap: Vec<PathBuf>,
    /// Shared libraries outside the bundles above: VST2 candidates.
    pub shared_libs: Vec<PathBuf>,
    /// A folder holding bin/ (and maybe lib/, share/): an install prefix.
    pub prefix: Option<PathBuf>,
    pub desktop_files: Vec<PathBuf>,
    /// File type (shared-mime-info) definitions.
    pub mime_definitions: Vec<PathBuf>,
    /// SVG and PNG images: icons, the file types' among them.
    pub images: Vec<PathBuf>,
}

fn lower_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn is_shared_lib(name: &str) -> bool {
    name.ends_with(".so") || name.contains(".so.")
}

pub fn scan(root: &Path) -> Contents {
    let mut c = Contents::default();
    walk(root, root, &mut c, 0);
    if c.executables.is_empty() {
        c.executables = std::mem::take(&mut c.scripts);
    }
    for v in [
        &mut c.appimages,
        &mut c.apks,
        &mut c.executables,
        &mut c.vst3,
        &mut c.lv2,
        &mut c.clap,
        &mut c.shared_libs,
        &mut c.desktop_files,
        &mut c.mime_definitions,
        &mut c.images,
    ] {
        v.sort();
    }
    c.prefix = find_prefix(root, &c);
    c
}

fn walk(root: &Path, dir: &Path, c: &mut Contents, depth: usize) {
    if depth > 12 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
        let name = lower_name(&path);
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            // Plugin bundles are folders; what is inside them belongs to them.
            if name.ends_with(".vst3") {
                c.vst3.push(rel);
            } else if name.ends_with(".lv2") {
                c.lv2.push(rel);
            } else if name.ends_with(".clap") {
                c.clap.push(rel);
            } else if name.ends_with(".app") || name == "__macosx" {
                // macOS bundles: nothing for Linux in there.
            } else {
                walk(root, &path, c, depth + 1);
            }
            continue;
        }
        if name.ends_with(".desktop") {
            c.desktop_files.push(rel);
            continue;
        }
        if name.ends_with(".vst3") {
            c.vst3.push(rel);
            continue;
        }
        if name.ends_with(".xml") {
            if crate::filetypes::is_definition_file(&path) {
                c.mime_definitions.push(rel);
            }
            continue;
        }
        if name.ends_with(".svg") || name.ends_with(".png") {
            c.images.push(rel);
            continue;
        }
        if name.ends_with(".clap") {
            c.clap.push(rel);
            continue;
        }
        match sniff(&path) {
            FileType::AppImage => c.appimages.push(rel),
            FileType::Apk => c.apks.push(rel),
            FileType::Elf => {
                if is_shared_lib(&name) || elf_is_library(&path) {
                    c.shared_libs.push(rel);
                } else {
                    c.executables.push(rel);
                }
            }
            _ if is_script(&path) => c.scripts.push(rel),
            _ => {}
        }
    }
}

/// A script: a file starting with `#!` (archives such as zip don't keep the
/// executable bit, so that is what tells one apart).
fn is_script(path: &Path) -> bool {
    use std::io::Read;
    let mut h = [0u8; 2];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut h)).is_ok() && &h == b"#!"
}

/// ELF shared objects have type ET_DYN like position-independent
/// executables; executables have a program interpreter (PT_INTERP), plain
/// libraries do not.
fn elf_is_library(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut h = [0u8; 64];
    if f.read_exact(&mut h).is_err() {
        return false;
    }
    let le = h[5] == 1;
    let rd16 = |b: &[u8]| {
        if le {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        }
    };
    let e_type = rd16(&h[16..18]);
    if e_type == 2 {
        return false; // ET_EXEC
    }
    if e_type != 3 {
        return true;
    }
    let is64 = h[4] == 2;
    let (phoff, phentsize, phnum) = if is64 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&h[0x20..0x28]);
        let off = if le { u64::from_le_bytes(b) } else { u64::from_be_bytes(b) };
        (off, rd16(&h[0x36..0x38]), rd16(&h[0x38..0x3a]))
    } else {
        let b = [h[0x1c], h[0x1d], h[0x1e], h[0x1f]];
        let off = if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) };
        (u64::from(off), rd16(&h[0x2a..0x2c]), rd16(&h[0x2c..0x2e]))
    };
    for i in 0..u64::from(phnum.min(64)) {
        let mut p = [0u8; 4];
        if f.seek(SeekFrom::Start(phoff + i * u64::from(phentsize))).is_err()
            || f.read_exact(&mut p).is_err()
        {
            return false;
        }
        let p_type = if le { u32::from_le_bytes(p) } else { u32::from_be_bytes(p) };
        if p_type == 3 {
            return false; // PT_INTERP: an executable
        }
    }
    true
}

/// An executable file: one marked executable, an ELF program or a script.
pub fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let Ok(m) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !m.is_file() {
        return false;
    }
    if m.permissions().mode() & 0o111 != 0 {
        return true;
    }
    is_script(path) || (sniff(path) == FileType::Elf && !is_shared_lib(&lower_name(path)) && !elf_is_library(path))
}

/// The folder whose bin/ holds an executable, if the package is laid out
/// as an install prefix (bin/, lib/, share/).
fn find_prefix(root: &Path, c: &Contents) -> Option<PathBuf> {
    let mut best: Option<PathBuf> = None;
    for exe in &c.executables {
        let parent = exe.parent()?;
        if parent.file_name().map(|n| n == "bin").unwrap_or(false) {
            let prefix = parent.parent().unwrap_or(Path::new("")).to_path_buf();
            if prefix.components().count() > 2 {
                continue;
            }
            let has_more = ["lib", "lib64", "share"]
                .iter()
                .any(|d| root.join(&prefix).join(d).is_dir());
            if !has_more {
                continue;
            }
            // An executable beside bin/ is the app: that bin/ and lib/ are
            // its own (helpers, libraries), not to be spread over the system's.
            if c.executables.iter().any(|e| e.parent() == Some(prefix.as_path())) {
                continue;
            }
            if best
                .as_ref()
                .is_none_or(|b| prefix.components().count() < b.components().count())
            {
                best = Some(prefix);
            }
        }
    }
    best
}

/// Folders that only document an app or fit it into the system: it runs
/// without them beside it.
const SIDE_FOLDERS: &[&str] = &[
    "doc", "docs", "man", "manual", "licenses", "license", "complete", "completion", "completions",
    "autocomplete", "contrib", "examples", "screenshots", "icons", "hicolor", "mimetypes", "applications",
    "mime", "systemd", "include",
];

/// The folder (relative to the package's root) that the executable `exe`
/// needs whole, if it needs more than itself: libraries, or folders of
/// models, resources or helpers. None: it can be installed alone.
pub fn bundle(root: &Path, c: &Contents, exe: &Path) -> Option<PathBuf> {
    let parent = exe.parent().unwrap_or(Path::new(""));
    let base = match parent.file_name() {
        Some(n) if n == "bin" => parent.parent().unwrap_or(Path::new("")),
        _ => parent,
    };
    let needs = c.shared_libs.iter().any(|l| l.starts_with(base)) || {
        let in_bin = base != parent;
        std::fs::read_dir(root.join(base)).ok()?.filter_map(|e| e.ok()).any(|e| {
            let own_bin = in_bin && e.file_name() == "bin";
            !own_bin && e.file_type().is_ok_and(|t| t.is_dir()) && holds_data(&e.path(), 0)
        })
    };
    needs.then(|| base.to_path_buf())
}

/// Whether a folder of a package holds something the app may load: not
/// plugin bundles, documentation, or what `scan` finds a place for.
fn holds_data(dir: &Path, depth: usize) -> bool {
    let name = lower_name(dir);
    let bundle = [".vst3", ".lv2", ".clap", ".app"].iter().any(|x| name.ends_with(x));
    if depth > 12 || bundle || name == "__macosx" || SIDE_FOLDERS.contains(&name.as_str()) {
        return false;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    rd.filter_map(|e| e.ok()).any(|e| match e.file_type() {
        Ok(t) if t.is_dir() => holds_data(&e.path(), depth + 1),
        Ok(_) => {
            let n = lower_name(&e.path());
            ![".vst3", ".clap", ".desktop", ".md"].iter().any(|x| n.ends_with(x))
        }
        Err(_) => false,
    })
}

/// The app among several executables, when the layout tells: the only one
/// that has all the others in folders beside it (its helpers).
pub fn top_executable(executables: &[PathBuf]) -> Option<&PathBuf> {
    executables.iter().find(|e| {
        let dir = e.parent().unwrap_or(Path::new(""));
        executables
            .iter()
            .all(|o| o == *e || o.starts_with(dir.join("bin")) || o.starts_with(dir.join("lib")))
    })
}

/// A kind for a file offered by a release or run, from its name.
pub fn guess_kind(name: &str) -> Kind {
    let n = name.to_ascii_lowercase();
    if n.ends_with(".appimage") || n.contains("appimage") {
        Kind::AppImage
    } else if n.ends_with(".apk") || n.contains("android") || n.contains("apk") {
        Kind::Apk
    } else if ["vst", "lv2", "clap", "plugin", "plug-in"]
        .iter()
        .any(|w| n.contains(w))
    {
        Kind::Plugin
    } else {
        Kind::Binary
    }
}

/// How well a file suits this computer (higher is better; None: not at
/// all, like checksums or Windows installers).
pub fn suitability(name: &str) -> Option<i32> {
    let n = name.to_ascii_lowercase();
    let junk = [
        ".sha256", ".sha256sum", ".sha512", ".sha512sum", ".sha1", ".md5", ".md5sum", ".sig", ".asc",
        ".minisig", ".sigstore", ".cosign", ".sbom", ".spdx", ".zsync", ".delta", ".patch",
        ".json", ".txt", ".pem", ".crt", ".blockmap", ".yml", ".yaml", ".msi", ".exe", ".dmg",
        ".pkg", ".msix", ".appx", ".deb", ".rpm", ".snap", ".flatpak", ".nupkg",
    ];
    if junk.iter().any(|j| n.ends_with(j)) || n.contains("checksum") || n.contains("sha256sums") {
        return None;
    }
    if n == "source code" || n.contains("-src.") || n.contains("_src.") || n.contains("-source") || n.contains("_source") || n.starts_with("source") {
        return None;
    }
    let mut score = 0;
    let other_os = ["windows", "win64", "win32", "-win.", "_win.", "macos", "darwin", "osx", "-mac", "_mac", "apple", "freebsd"];
    // As a word: not the end of "studios".
    let ios = n.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "ios");
    if ios || other_os.iter().any(|o| n.contains(o)) {
        score -= 50;
    }
    if n.contains("linux") {
        score += 20;
    }
    let arch = std::env::consts::ARCH;
    let (mine, others): (&[&str], &[&str]) = match arch {
        "aarch64" => (&["aarch64", "arm64"], &["x86_64", "amd64", "x64", "i686", "i386", "armv7", "armhf"]),
        _ => (&["x86_64", "amd64", "x64"], &["aarch64", "arm64", "armv7", "armhf", "i686", "i386", "riscv", "ppc64"]),
    };
    if mine.iter().any(|m| n.contains(m)) {
        score += 15;
    } else if others.iter().any(|o| n.contains(o)) {
        score -= 40;
    }
    if n.ends_with(".appimage") {
        score += 12;
    } else if n.ends_with(".apk") {
        score += 2;
        // A watch's build: the phone's, if there is one, is likelier.
        if n.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| ["wear", "wearos", "watch"].contains(&w)) {
            score -= 5;
        }
    } else if n.ends_with(".tar.gz") || n.ends_with(".tgz") || n.ends_with(".tar.xz") || n.ends_with(".zip") || n.ends_with(".tar.zst") {
        score += 6;
    }
    if n.contains("musl") {
        score -= 2;
    }
    if n.contains("debug") || n.contains("symbols") || n.contains("dbg") {
        score -= 15;
    }
    Some(score)
}

/// The file to pick by default among those offered.
pub fn best_candidate<'a>(names: impl Iterator<Item = &'a str>) -> Option<usize> {
    names
        .enumerate()
        .filter_map(|(i, n)| suitability(n).map(|s| (i, s)))
        .max_by_key(|(i, s)| (*s, -(*i as i64)))
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(guess_kind("Chippy-x86_64.AppImage"), Kind::AppImage);
        assert_eq!(guess_kind("chippy-android.apk"), Kind::Apk);
        assert_eq!(guess_kind("Surge-XT-linux-vst3-lv2.zip"), Kind::Plugin);
        assert_eq!(guess_kind("chippy-linux-x86_64.tar.gz"), Kind::Binary);
    }

    #[test]
    fn picks_the_linux_file() {
        let names = [
            "app-windows-x64.zip",
            "app-macos.dmg",
            "app-linux-aarch64.tar.gz",
            "app-linux-x86_64.tar.gz",
            "SHA256SUMS.txt",
        ];
        let i = best_candidate(names.iter().copied()).unwrap();
        if std::env::consts::ARCH == "x86_64" {
            assert_eq!(names[i], "app-linux-x86_64.tar.gz");
        }
        assert_eq!(suitability("SHA256SUMS.txt"), None);
        assert_eq!(suitability("setup.exe"), None);
        assert_eq!(suitability("app-linux-x86_64.AppImage.zsync"), None);
        assert_eq!(suitability("studios-linux.zip"), suitability("studioz-linux.zip"));
        assert!(suitability("app-wear.apk") < suitability("app.apk"));
        assert!(suitability("app-ios.zip") < suitability("app-linux.zip"));
    }

    #[test]
    fn scans_a_package() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        let elf_exec = {
            // A minimal ELF64 header of type ET_EXEC.
            let mut h = vec![0u8; 64];
            h[..4].copy_from_slice(b"\x7fELF");
            h[4] = 2;
            h[5] = 1;
            h[16] = 2;
            h
        };
        let elf_lib = {
            let mut h = elf_exec.clone();
            h[16] = 3;
            h
        };
        std::fs::create_dir_all(r.join("pkg/bin")).unwrap();
        std::fs::create_dir_all(r.join("pkg/share/applications")).unwrap();
        std::fs::create_dir_all(r.join("pkg/Plug.vst3/Contents/x86_64-linux")).unwrap();
        std::fs::create_dir_all(r.join("pkg/Plug.lv2")).unwrap();
        std::fs::write(r.join("pkg/bin/tool"), &elf_exec).unwrap();
        std::fs::write(r.join("pkg/share/applications/tool.desktop"), "x").unwrap();
        std::fs::write(r.join("pkg/Plug.vst3/Contents/x86_64-linux/Plug.so"), &elf_lib).unwrap();
        std::fs::write(r.join("pkg/Plug.clap"), &elf_lib).unwrap();
        std::fs::write(r.join("pkg/PlugVST2.so"), &elf_lib).unwrap();
        std::fs::write(
            r.join("pkg/tool.xml"),
            "<mime-info xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\"/>",
        )
        .unwrap();
        std::fs::write(r.join("pkg/other.xml"), "<config/>").unwrap();
        std::fs::write(r.join("pkg/tool.svg"), "<svg/>").unwrap();
        let c = scan(r);
        assert_eq!(c.executables, vec![PathBuf::from("pkg/bin/tool")]);
        assert_eq!(c.vst3, vec![PathBuf::from("pkg/Plug.vst3")]);
        assert_eq!(c.lv2, vec![PathBuf::from("pkg/Plug.lv2")]);
        assert_eq!(c.clap, vec![PathBuf::from("pkg/Plug.clap")]);
        assert_eq!(c.shared_libs, vec![PathBuf::from("pkg/PlugVST2.so")]);
        assert_eq!(c.prefix, Some(PathBuf::from("pkg")));
        assert_eq!(c.desktop_files.len(), 1);
        assert_eq!(c.mime_definitions, vec![PathBuf::from("pkg/tool.xml")]);
        assert_eq!(c.images, vec![PathBuf::from("pkg/tool.svg")]);
        // A script beside an ELF program is not the executable.
        std::fs::write(r.join("pkg/bin/helper.sh"), "#!/bin/sh\n").unwrap();
        assert_eq!(scan(r).executables, vec![PathBuf::from("pkg/bin/tool")]);
    }

    #[test]
    fn a_launcher_script_is_the_executable() {
        // As in an Actions artifact holding a self-extracting launcher (a
        // shell script with the app appended), its executable bit lost to zip.
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        let mut script = b"#!/bin/sh\nexec electron \"$0\"\nexit\n".to_vec();
        script.extend_from_slice(&[0, 159, 146, 150, 255]);
        std::fs::write(r.join("app"), &script).unwrap();
        std::fs::write(r.join("README"), "not a script").unwrap();
        let c = scan(r);
        assert_eq!(c.executables, vec![PathBuf::from("app")]);
        assert!(is_executable_file(&r.join("app")));
        assert!(!is_executable_file(&r.join("README")));
    }
}
