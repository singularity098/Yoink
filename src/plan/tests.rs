use super::*;
use crate::library::{Channel, Formats, Installed, Source};
use std::os::unix::fs::PermissionsExt;

struct Env {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    dirs: Dirs,
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let d = |n: &str| root.join("home").join(n).display().to_string();
    let dirs = Dirs {
        appimage: d("Applications"),
        bin: d("bin"),
        lib: d("lib"),
        apps: String::new(),
        share: d("share"),
        package: d("packages"),
        vst2: d("vst"),
        vst3: d("vst3"),
        lv2: d("lv2"),
        clap: d("clap"),
        apk: d("apk"),
        app_subdirs: true,
    };
    Env {
        _tmp: tmp,
        root,
        dirs,
    }
}

fn remote(name: &str, version: &str) -> Remote {
    Remote {
        key: format!("k-{version}"),
        version: version.into(),
        file_name: name.into(),
        size: 10,
        url: String::new(),
        accept: String::new(),
        needs_token: false,
        checksum: None,
        note: String::new(),
        web: String::new(),
        published: String::new(),
    }
}

fn app(kind: Kind) -> (App, Deployment) {
    let dep = Deployment::new(
        "1".into(),
        Channel::Releases { prerelease: false },
        kind,
        "*".into(),
    );
    let app = App {
        id: "o-tool".into(),
        name: "Tool".into(),
        source: Source::parse("o/tool").unwrap(),
        icon: None,
        icon_source: IconSource::None,
        icon_auto: false,
        description: String::new(),
        group: String::new(),
        deployments: vec![dep.clone()],
    };
    (app, dep)
}

fn elf(exec: bool) -> Vec<u8> {
    let mut h = vec![0u8; 64];
    h[..4].copy_from_slice(b"\x7fELF");
    h[4] = 2;
    h[5] = 1;
    h[16] = if exec { 2 } else { 3 };
    h
}

fn write(path: &Path, data: &[u8], mode: u32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A staged archive: `files` unpacked into a folder beside a dummy download.
fn staged(env: &Env, name: &str, files: &[(&str, Vec<u8>, u32)]) -> Staged {
    let dir = env.root.join("staging").join(name);
    let file = dir.join("download").join(name);
    write(&file, b"package", 0o644);
    let x = dir.join("unpacked");
    for (p, data, mode) in files {
        write(&x.join(p), data, *mode);
    }
    Staged {
        contents: detect::scan(&x),
        dir,
        file,
        ftype: FileType::TarGz,
        verified: None,
        unpacked: Some(x),
    }
}

fn ready(p: Prep) -> Task {
    match p {
        Prep::Ready(t) => *t,
        Prep::UpToDate => panic!("up to date"),
        Prep::NeedPick(p) => panic!("needs a pick: {p:?}"),
    }
}

fn stops(env: &Env) -> Vec<PathBuf> {
    crate::config::DIR_INFO
        .iter()
        .filter_map(|d| env.dirs.path(d.0).ok())
        .chain([env.dirs.desktop().unwrap(), env.dirs.icons().unwrap()])
        .collect()
}

#[test]
fn binary_prefix_layout() {
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let (app, dep) = app(Kind::Binary);
    let s = staged(
        &env,
        "tool-1.0.tar.gz",
        &[
            ("tool-1.0/bin/tool", elf(true), 0o755),
            ("tool-1.0/lib/libtool.so", elf(false), 0o644),
            ("tool-1.0/share/tool/data.txt", b"d".to_vec(), 0o644),
            ("tool-1.0/etc/tool.conf", b"c".to_vec(), 0o644),
        ],
    );
    let t = ready(build(&ctx, &app, &dep, &remote("tool-1.0.tar.gz", "v1.0"), &s).unwrap());
    let h = env.root.join("home");
    assert_eq!(
        t.new_files,
        vec![
            h.join("packages/tool/tool-1.0.tar.gz"),
            h.join("bin/tool"),
            h.join("lib/libtool.so"),
            h.join("share/tool/data.txt"),
            h.join("share/applications/tool.desktop"),
        ]
    );
    assert!(t
        .rows()
        .iter()
        .any(|r| r.verb == "Note" && r.text.contains("not deployed: etc")));
    let (placed, r) = apply(&t, &stops(&env));
    r.unwrap();
    assert_eq!(placed, t.new_files);
    let mode = std::fs::metadata(h.join("bin/tool")).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111);
    assert_eq!(std::fs::read(h.join("share/tool/data.txt")).unwrap(), b"d");
}

#[test]
fn packages_without_app_subdirs() {
    let mut env = env();
    env.dirs.app_subdirs = false;
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let (app, dep) = app(Kind::Binary);
    let s = staged(&env, "tool-1.0.tar.gz", &[("tool-1.0/bin/tool", elf(true), 0o755)]);
    let t = ready(build(&ctx, &app, &dep, &remote("tool-1.0.tar.gz", "v1.0"), &s).unwrap());
    let h = env.root.join("home");
    assert_eq!(t.new_files[0], h.join("packages/tool-1.0.tar.gz"));
}

#[test]
fn update_replaces_and_removes_old_files() {
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let h = env.root.join("home");
    let (app, mut dep) = app(Kind::Binary);
    // Version 1: a different package name, an extra data file.
    write(&h.join("packages/tool/tool-1.0.tar.gz"), b"old", 0o644);
    write(&h.join("bin/tool"), b"old", 0o755);
    write(&h.join("share/tool/old/gone.txt"), b"old", 0o644);
    dep.installed = Some(Installed {
        key: "k-v1".into(),
        version: "v1".into(),
        files: vec![
            h.join("packages/tool/tool-1.0.tar.gz"),
            h.join("bin/tool"),
            h.join("share/tool/old/gone.txt"),
        ],
        when: 0,
    });
    let s = staged(
        &env,
        "tool-2.0.tar.gz",
        &[("tool-2.0/tool", elf(true), 0o755), ("tool-2.0/README", b"r".to_vec(), 0o644)],
    );
    let t = ready(build(&ctx, &app, &dep, &remote("tool-2.0.tar.gz", "v2"), &s).unwrap());
    let rows = t.rows();
    assert!(rows.iter().any(|r| r.verb == "Replace" && r.text.ends_with("bin/tool")));
    assert!(rows.iter().any(|r| r.verb == "Delete" && r.text.ends_with("tool-1.0.tar.gz")));
    assert!(rows.iter().any(|r| r.verb == "Delete" && r.text.ends_with("gone.txt")));
    assert_eq!(rows[0].detail, "v1 → v2");
    let (_, r) = apply(&t, &stops(&env));
    r.unwrap();
    assert!(!h.join("packages/tool/tool-1.0.tar.gz").exists());
    assert!(h.join("packages/tool/tool-2.0.tar.gz").exists());
    assert_eq!(std::fs::read(h.join("bin/tool")).unwrap(), elf(true));
    // Emptied folders are pruned, up to the share folder itself.
    assert!(!h.join("share/tool").exists());
    assert!(h.join("share").exists());
}

#[test]
fn several_executables_need_a_pick_once() {
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let (app, mut dep) = app(Kind::Binary);
    let s = staged(
        &env,
        "t.zip",
        &[("t/tool", elf(true), 0o755), ("t/tool-helper", elf(true), 0o755)],
    );
    let r = remote("t.zip", "v1");
    let Prep::NeedPick(p) = build(&ctx, &app, &dep, &r, &s).unwrap() else {
        panic!("expected a pick");
    };
    assert_eq!(p.options, vec!["t/tool", "t/tool-helper"]);
    dep.inner = crate::pattern::derive(&p.options[1], Some(&p.version));
    dep.install_name = "helper".into();
    let t = ready(build(&ctx, &app, &dep, &r, &s).unwrap());
    assert!(t.new_files.contains(&env.root.join("home/bin/helper")));
}

#[test]
fn a_zipped_launcher_script_is_installed_executable() {
    // An Actions artifact holding a self-extracting launcher script (a shell
    // script with the app appended); zip lost its executable bit.
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let (app, dep) = app(Kind::Binary);
    let mut script = b"#!/bin/sh\nexit 0\n".to_vec();
    script.extend_from_slice(&[0, 0xff, 0xfe]);
    let mut s = staged(&env, "tool-1.0-linux-any.zip", &[("tool", script.clone(), 0o644)]);
    s.ftype = FileType::Zip;
    let t = ready(build(&ctx, &app, &dep, &remote("tool-1.0-linux-any.zip", "v1.0"), &s).unwrap());
    let h = env.root.join("home");
    assert!(t.new_files.contains(&h.join("bin/tool")));
    let (_, r) = apply(&t, &stops(&env));
    r.unwrap();
    assert_eq!(std::fs::read(h.join("bin/tool")).unwrap(), script);
    let mode = std::fs::metadata(h.join("bin/tool")).unwrap().permissions().mode();
    assert_ne!(mode & 0o111, 0);
}

#[test]
fn plugins_go_to_their_folders() {
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let h = env.root.join("home");
    let (app, mut dep) = app(Kind::Plugin);
    let s = staged(
        &env,
        "synth.zip",
        &[
            ("Synth.vst3/Contents/x86_64-linux/Synth.so", elf(false), 0o755),
            ("Synth.lv2/manifest.ttl", b"m".to_vec(), 0o644),
            ("Synth.clap", elf(false), 0o755),
            ("vst2/Synth.so", elf(false), 0o755),
        ],
    );
    let r = remote("synth.zip", "v1");
    let Prep::NeedPick(p) = build(&ctx, &app, &dep, &r, &s).unwrap() else {
        panic!("expected the VST2 pick");
    };
    assert!(p.multi && p.vst2);
    assert_eq!(p.options, vec!["vst2/Synth.so"]);
    dep.vst2 = vec!["vst2/Synth.so".into()];
    // An older bundle in place is replaced whole.
    write(&h.join("vst3/Synth.vst3/stale.txt"), b"s", 0o644);
    dep.installed = Some(Installed {
        key: "k0".into(),
        version: "v0".into(),
        files: vec![h.join("vst3/Synth.vst3")],
        when: 0,
    });
    let t = ready(build(&ctx, &app, &dep, &r, &s).unwrap());
    for want in ["vst3/Synth.vst3", "lv2/Synth.lv2", "clap/Synth.clap", "vst/Synth.so", "packages/tool/synth.zip"] {
        assert!(t.new_files.contains(&h.join(want)), "{want}: {:?}", t.new_files);
    }
    let (_, res) = apply(&t, &stops(&env));
    res.unwrap();
    assert!(h.join("vst3/Synth.vst3/Contents/x86_64-linux/Synth.so").is_file());
    assert!(!h.join("vst3/Synth.vst3/stale.txt").exists());
    assert!(h.join("lv2/Synth.lv2/manifest.ttl").is_file());

    // VST2 turned off: no pick needed.
    let mut dep2 = dep.clone();
    dep2.vst2.clear();
    dep2.formats = Formats {
        vst2: false,
        ..Formats::default()
    };
    let t = ready(build(&ctx, &app, &dep2, &r, &s).unwrap());
    assert!(!t.new_files.contains(&h.join("vst/Synth.so")));
}

#[test]
fn appimage_from_a_zip_with_desktop_entry() {
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let h = env.root.join("home");
    let (app, dep) = app(Kind::AppImage);
    assert!(dep.desktop);
    let mut ai = elf(true);
    ai[8] = b'A';
    ai[9] = b'I';
    ai[10] = 2;
    let s = staged(&env, "Tool-x86_64.AppImage.zip", &[("Tool-1.2-x86_64.AppImage", ai, 0o644)]);
    // A file already there that Yoink did not put there.
    write(&h.join("share/applications/tool.desktop"), b"mine", 0o644);
    let t = ready(build(&ctx, &app, &dep, &remote("Tool-x86_64.AppImage.zip", "v1.2"), &s).unwrap());
    let exe = h.join("Applications/Tool-1.2-x86_64.AppImage");
    assert_eq!(t.new_files[0], exe);
    let rows = t.rows();
    assert!(rows.iter().any(|r| r.verb == "Note" && r.text.contains("archive is then discarded")));
    let desktop = rows.iter().find(|r| r.text.ends_with("tool.desktop")).unwrap();
    assert_eq!(desktop.tone, 8, "an unmanaged file is flagged");
    let (_, res) = apply(&t, &stops(&env));
    res.unwrap();
    let mode = std::fs::metadata(&exe).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111);
    let text = std::fs::read_to_string(h.join("share/applications/tool.desktop")).unwrap();
    assert!(text.contains(&format!("Exec={} %U", exe.display())), "{text}");
}

#[test]
fn removal_deletes_everything_recorded() {
    let env = env();
    let h = env.root.join("home");
    let (mut app, mut dep) = app(Kind::Apk);
    write(&h.join("apk/tool.apk"), b"a", 0o644);
    dep.installed = Some(Installed {
        key: "k".into(),
        version: "v".into(),
        files: vec![h.join("apk/tool.apk"), h.join("apk/missing.apk")],
        when: 0,
    });
    app.deployments = vec![dep];
    let t = removal(&Library::default(), &app, None);
    assert_eq!(t.rows().iter().filter(|r| r.verb == "Delete").count(), 1);
    let (_, res) = apply(&t, &stops(&env));
    res.unwrap();
    assert!(!h.join("apk/tool.apk").exists());
    assert!(h.join("apk").exists());
}

#[test]
fn yoink_reinstalls_over_itself() {
    use std::io::Read;
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let h = env.root.join("home");
    let (mut app, mut dep) = app(Kind::AppImage);
    app.source = Source::parse("singularity098/yoink").unwrap();
    assert!(app.is_yoink());
    let exe = h.join("Applications/Yoink-x86_64.AppImage");
    // The version installed (and running) now, recorded as this deployment's.
    write(&exe, b"old yoink", 0o755);
    dep.installed = Some(Installed {
        key: "k-v1".into(),
        version: "v1".into(),
        files: vec![exe.clone()],
        when: 0,
    });
    let mut ai = elf(true);
    ai[8] = b'A';
    ai[9] = b'I';
    ai[10] = 2;
    let dir = env.root.join("staging/yoink");
    let file = dir.join("download/Yoink-x86_64.AppImage");
    write(&file, &ai, 0o644);
    let s = Staged {
        contents: Contents::default(),
        dir,
        file,
        ftype: FileType::AppImage,
        verified: None,
        unpacked: None,
    };
    // The same version again (Force update), over the running AppImage.
    let t = ready(build(&ctx, &app, &dep, &remote("Yoink-x86_64.AppImage", "v1"), &s).unwrap());
    let rows = t.rows();
    assert!(rows.iter().any(|r| r.verb == "Note" && r.text.contains("this is Yoink itself")));
    assert!(!rows.iter().any(|r| r.tone == 8), "no warnings: {rows:?}");
    // Its desktop entry follows the deployment's setting, like any app's:
    // Yoink's own entry and icon, pointed at where it was delivered.
    let entry = h.join("share/applications/yoink.desktop");
    let icon = h.join("share/icons").join(crate::desktop::icon_file_name("yoink", crate::desktop::own_icon(), "svg"));
    assert_eq!(t.new_files, vec![exe.clone(), icon.clone(), entry.clone()]);
    assert_eq!(t.exe.as_ref(), Some(&exe), "what a restart runs");
    let mut running = std::fs::File::open(&exe).unwrap();
    let (_, res) = apply(&t, &stops(&env));
    res.unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), ai);
    // The running copy is untouched: the new one was renamed into place.
    let mut old = String::new();
    running.read_to_string(&mut old).unwrap();
    assert_eq!(old, "old yoink");
    let text = std::fs::read_to_string(&entry).unwrap();
    assert!(text.contains(&format!("Exec={}\n", exe.display())), "{text}");
    assert!(text.contains(&format!("Icon={}\n", icon.display())), "{text}");
    assert!(text.contains("StartupWMClass=yoink\n"), "{text}");
    assert_eq!(std::fs::read(&icon).unwrap(), crate::desktop::own_icon());
}

#[test]
fn yoink_replaces_the_entry_it_wrote_for_itself() {
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let h = env.root.join("home");
    // The entry and icon an older Yoink wrote from its Options switch.
    let entry = h.join("share/applications/yoink.desktop");
    let old_icon = h.join("share/icons/yoink.svg");
    let icon = h.join("share/icons").join(crate::desktop::icon_file_name("yoink", crate::desktop::own_icon(), "svg"));
    write(&entry, b"[Desktop Entry]\nName=Yoink\nExec=/old/yoink\nX-Yoink-Self=true\n", 0o644);
    write(&old_icon, b"<svg/>", 0o644);
    let (mut app, mut dep) = app(Kind::Binary);
    app.source = Source::parse("singularity098/yoink").unwrap();
    dep.desktop = true;
    let dir = env.root.join("staging/yoink");
    let file = dir.join("download/yoink-x86_64-linux");
    write(&file, &elf(true), 0o644);
    let s = Staged {
        contents: Contents::default(),
        dir,
        file,
        ftype: FileType::Elf,
        verified: None,
        unpacked: None,
    };
    let t = ready(build(&ctx, &app, &dep, &remote("yoink-x86_64-linux", "v2"), &s).unwrap());
    let rows = t.rows();
    assert!(!rows.iter().any(|r| r.tone == 8 || r.detail.contains("did not install")), "{rows:?}");
    assert!(t.new_files.contains(&entry) && t.new_files.contains(&icon));
    // The old icon, under its old name, goes.
    let (_, res) = apply(&t, &stops(&env));
    res.unwrap();
    assert!(!old_icon.exists() && icon.is_file());
}

#[test]
fn yoink_restarts_into_its_binary_not_the_kept_zip() {
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let (mut app, mut dep) = app(Kind::Binary);
    app.source = Source::parse("singularity098/yoink").unwrap();
    dep.desktop = false;
    // An Actions build: the binary inside a zip, which is kept.
    let s = staged(&env, "yoink-x86_64-linux.zip", &[("yoink-x86_64-linux", elf(true), 0o644)]);
    let t = ready(build(&ctx, &app, &dep, &remote("yoink-x86_64-linux.zip", "v2"), &s).unwrap());
    let exe = env.dirs.path("bin").unwrap().join("yoink");
    assert!(t.new_files[0].ends_with("yoink-x86_64-linux.zip"), "{:?}", t.new_files);
    assert_eq!(t.exe.as_ref(), Some(&exe));
    let (_, res) = apply(&t, &stops(&env));
    res.unwrap();
    let mode = std::fs::metadata(&exe).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111, "executable");
}

#[test]
fn yoink_takes_the_icon_its_release_brings() {
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let (mut app, mut dep) = app(Kind::Binary);
    app.source = Source::parse("singularity098/yoink").unwrap();
    dep.desktop = true;
    // The new version's icon, not the one built into this (older) Yoink.
    let new_icon = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><path d=\"M0 0\"/></svg>".to_vec();
    assert_ne!(new_icon, crate::desktop::own_icon());
    let s = staged(
        &env,
        "Yoink-2.0-linux-x86_64.tar.gz",
        &[("yoink", elf(true), 0o755), ("yoink.svg", new_icon.clone(), 0o644)],
    );
    let t = ready(build(&ctx, &app, &dep, &remote("Yoink-2.0-linux-x86_64.tar.gz", "v2"), &s).unwrap());
    let icon = env.dirs.icons().unwrap().join(crate::desktop::icon_file_name("yoink", &new_icon, "svg"));
    let entry = env.dirs.desktop().unwrap().join("yoink.desktop");
    assert!(t.new_files.contains(&icon), "{:?}", t.new_files);
    let (_, res) = apply(&t, &stops(&env));
    res.unwrap();
    assert_eq!(std::fs::read(&icon).unwrap(), new_icon);
    let text = std::fs::read_to_string(&entry).unwrap();
    assert!(text.contains(&format!("Icon={}\n", icon.display())), "{text}");
}

#[test]
fn yoink_updates_itself_as_a_binary() {
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let (mut app, mut dep) = app(Kind::Binary);
    app.source = Source::parse("singularity098/yoink").unwrap();
    dep.desktop = true;
    let dir = env.root.join("staging/yoink");
    let file = dir.join("download/yoink-x86_64-linux");
    let bin = elf(false);
    write(&file, &bin, 0o644);
    let s = Staged {
        contents: Contents::default(),
        dir,
        file,
        ftype: FileType::Elf,
        verified: None,
        unpacked: None,
    };
    let t = ready(build(&ctx, &app, &dep, &remote("yoink-x86_64-linux", "v2"), &s).unwrap());
    let rows = t.rows();
    assert!(rows.iter().any(|r| r.verb == "Note" && r.text.contains("this is Yoink itself")));
    let exe = env.dirs.path("bin").unwrap().join("yoink");
    let entry = env.dirs.desktop().unwrap().join("yoink.desktop");
    let icon = env.dirs.icons().unwrap().join(crate::desktop::icon_file_name("yoink", crate::desktop::own_icon(), "svg"));
    assert_eq!(t.new_files, vec![exe.clone(), icon, entry], "installed as `yoink`, with its desktop entry");
    assert_eq!(t.exe.as_ref(), Some(&exe));
    let (_, res) = apply(&t, &stops(&env));
    res.unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), bin);
}

#[test]
fn flat_package_brings_its_entry_and_file_types() {
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext {
        dirs: &env.dirs,
        library: &lib,
    };
    let (app, dep) = app(Kind::Binary);
    let xml = br#"<?xml version="1.0"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-tool"><glob pattern="*.tl"/></mime-type>
</mime-info>
"#;
    let s = staged(
        &env,
        "Tool-1.0.tar.gz",
        &[
            ("Tool-1.0/tool", elf(true), 0o755),
            ("Tool-1.0/tool.desktop", b"[Desktop Entry]\nType=Application\nName=Tool\nExec=tool %f\nIcon=tool\nMimeType=application/x-tool;\n".to_vec(), 0o644),
            ("Tool-1.0/tool.xml", xml.to_vec(), 0o644),
            ("Tool-1.0/mimetypes/application-x-tool.svg", b"<svg/>".to_vec(), 0o644),
        ],
    );
    let t = ready(build(&ctx, &app, &dep, &remote("Tool-1.0.tar.gz", "v1.0"), &s).unwrap());
    let h = env.root.join("home");
    for f in [
        h.join("share/applications/tool.desktop"),
        h.join("share/mime/packages/tool.xml"),
        h.join("share/icons/hicolor/scalable/mimetypes/application-x-tool.svg"),
    ] {
        assert!(t.new_files.contains(&f), "{f:?} not in {:?}", t.new_files);
    }
    assert!(t.rows().iter().any(|r| r.text.contains("registers 1 file type: application/x-tool")));
    let (_, r) = apply(&t, &stops(&env));
    r.unwrap();
    let entry = std::fs::read_to_string(h.join("share/applications/tool.desktop")).unwrap();
    assert!(entry.contains("MimeType=application/x-tool;\n"), "{entry}");
    assert!(entry.contains(&format!("Exec={} %f\n", h.join("bin/tool").display())), "{entry}");
    let refresh = crate::filetypes::Refresh::of(t.touched());
    assert_eq!(refresh.mime, vec![h.join("share/mime")]);
    assert_eq!(refresh.hicolor, vec![h.join("share/icons/hicolor")]);
}

fn installed(version: &str, files: Vec<PathBuf>) -> Installed {
    Installed {
        key: format!("k-{version}"),
        version: version.into(),
        files,
        when: 0,
    }
}

#[test]
fn files_shared_with_another_deployment_stay() {
    let env = env();
    let h = env.root.join("home");
    let (shared, own) = (h.join("bin/tool"), h.join("bin/old"));
    write(&shared, b"x", 0o755);
    write(&own, b"x", 0o755);
    let (mut app, dep) = app(Kind::Binary);
    app.deployments[0].installed = Some(installed("v1", vec![shared.clone(), own.clone()]));
    app.deployments.push(Deployment { id: "2".into(), ..dep });
    app.deployments[1].installed = Some(installed("v1", vec![shared.clone()]));
    let mut other = app.clone();
    other.id = "o-other".into();
    other.deployments.truncate(1);
    other.deployments[0].installed = None;
    let mut lib = Library { apps: vec![app.clone(), other] };
    let deletes = |t: &Task| -> Vec<PathBuf> {
        t.actions
            .iter()
            .filter_map(|a| match a {
                Action::Delete { path, .. } => Some(path.clone()),
                _ => None,
            })
            .collect()
    };
    // One of its two deployments: the other still has the file.
    let t = removal(&lib, &app, Some("1"));
    assert_eq!(deletes(&t), vec![own.clone()]);
    assert!(t.actions.iter().any(|a| matches!(a, Action::Note(n) if n.contains("stays"))));
    // The whole app: once each.
    assert_eq!(deletes(&removal(&lib, &app, None)), vec![shared.clone(), own.clone()]);
    // Another app has it too.
    lib.apps[1].deployments[0].installed = Some(installed("v1", vec![shared.clone()]));
    assert_eq!(deletes(&removal(&lib, &app, None)), vec![own]);
}

#[test]
fn the_same_folder_by_another_path_is_not_deleted() {
    let env = env();
    let h = env.root.join("home");
    write(&h.join("bin/tool"), b"old", 0o755);
    std::os::unix::fs::symlink(h.join("bin"), h.join("bin-link")).unwrap();
    let (mut app, mut dep) = app(Kind::Binary);
    // Installed through the link; the setting now names the folder itself.
    dep.installed = Some(installed("v1", vec![h.join("bin-link/tool")]));
    app.deployments = vec![dep.clone()];
    let lib = Library { apps: vec![app.clone()] };
    let ctx = PlanContext { dirs: &env.dirs, library: &lib };
    let s = staged(&env, "t.zip", &[("tool", elf(true), 0o755)]);
    let t = ready(build(&ctx, &app, &dep, &remote("t.zip", "v2"), &s).unwrap());
    assert!(!t.actions.iter().any(|a| matches!(a, Action::Delete { .. })), "{:?}", t.actions);
    apply(&t, &stops(&env)).1.unwrap();
    assert_eq!(std::fs::read(h.join("bin/tool")).unwrap(), elf(true));
}

#[test]
fn a_prefix_package_finds_its_main_executable() {
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext { dirs: &env.dirs, library: &lib };
    let (app, mut dep) = app(Kind::Binary);
    let files = [
        ("t/bin/a-helper", elf(true), 0o755),
        ("t/bin/tool", elf(true), 0o755),
        ("t/lib/libt.so", elf(false), 0o644),
    ];
    let bin = env.root.join("home/bin");
    let r = remote("t.tar.gz", "v1");
    // The one named after the app, not the first.
    let t = ready(build(&ctx, &app, &dep, &r, &staged(&env, "a", &files)).unwrap());
    assert_eq!(t.exe, Some(bin.join("tool")));
    // The other name goes to that one alone.
    dep.install_name = "renamed".into();
    let t = ready(build(&ctx, &app, &dep, &r, &staged(&env, "b", &files)).unwrap());
    assert_eq!(t.exe, Some(bin.join("renamed")));
    assert!(t.new_files.contains(&bin.join("a-helper")) && !t.new_files.contains(&bin.join("tool")));
    // The one picked.
    dep.inner = "t/bin/a-*".into();
    let t = ready(build(&ctx, &app, &dep, &r, &staged(&env, "c", &files)).unwrap());
    assert_eq!(t.exe, Some(bin.join("renamed")));
    assert!(t.new_files.contains(&bin.join("tool")) && !t.new_files.contains(&bin.join("a-helper")));
}

#[test]
fn a_folder_replaces_a_file_and_back() {
    let env = env();
    let (src_dir, src_file, dest) = (env.root.join("d"), env.root.join("f"), env.root.join("out/x.vst3"));
    write(&src_dir.join("in/file"), b"in", 0o644);
    write(&src_file, b"file", 0o644);
    place(&src_file, &dest, false, false).unwrap();
    place(&src_dir, &dest, true, false).unwrap();
    assert_eq!(std::fs::read(dest.join("in/file")).unwrap(), b"in");
    place(&src_file, &dest, false, false).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), b"file");
    // Nothing left beside it, nor by one that fails.
    assert!(place(&env.root.join("missing"), &dest, false, false).is_err());
    assert_eq!(std::fs::read_dir(dest.parent().unwrap()).unwrap().count(), 1);
}

/// A player with its own libraries, model and helpers beside it.
fn player(env: &Env, name: &str, helpers: bool) -> Staged {
    let mut files = vec![
        ("p/tool", elf(true), 0o755),
        ("p/install.sh", b"#!/bin/sh\n".to_vec(), 0o755),
        ("p/lib/rife.so", elf(false), 0o644),
        ("p/models/rife/flownet.bin", b"model".to_vec(), 0o644),
    ];
    if helpers {
        // (As from a zip, which loses the executable bit.)
        files.push(("p/bin/ffmpeg", elf(true), 0o644));
        files.push(("p/bin/qjs", elf(true), 0o644));
    }
    staged(env, name, &files)
}

#[test]
fn an_app_with_its_own_files_is_kept_together() {
    let env = env();
    let mut lib = Library::default();
    let h = env.root.join("home");
    let (mut app, mut dep) = app(Kind::Binary);
    // The version before was the executable alone.
    write(&h.join("bin/tool"), b"old", 0o755);
    dep.installed = Some(installed("v0", vec![h.join("bin/tool")]));
    app.deployments = vec![dep.clone()];
    lib.apps = vec![app.clone()];
    for (helpers, version) in [(false, "v1"), (true, "v2"), (false, "v3")] {
        let name = format!("tool-{version}.tar.gz");
        let s = player(&env, &name, helpers);
        let ctx = PlanContext { dirs: &env.dirs, library: &lib };
        let t = ready(build(&ctx, &app, &dep, &remote(&name, version), &s).unwrap());
        assert!(!t.rows().iter().any(|r| r.tone == 8), "{:?}", t.rows());
        let (placed, r) = apply(&t, &stops(&env));
        r.unwrap();
        let home = h.join("lib/yoink/tool");
        assert_eq!(h.join("bin/tool").canonicalize().unwrap(), home.join("tool").canonicalize().unwrap());
        assert!(home.join("lib/rife.so").is_file() && home.join("models/rife/flownet.bin").is_file());
        assert!(!h.join("bin/ffmpeg").exists() && !h.join("lib/rife.so").exists());
        assert_eq!(home.join("bin/ffmpeg").exists(), helpers);
        if helpers {
            let mode = std::fs::metadata(home.join("bin/ffmpeg")).unwrap().permissions().mode();
            assert_ne!(mode & 0o111, 0);
        }
        dep.installed = Some(installed(version, placed));
        app.deployments = vec![dep.clone()];
        lib.apps = vec![app.clone()];
    }
    let (_, r) = apply(&removal(&lib, &app, None), &stops(&env));
    r.unwrap();
    assert!(std::fs::symlink_metadata(h.join("bin/tool")).is_err());
    assert!(!h.join("lib/yoink").exists() && h.join("lib").exists());
}

#[test]
fn app_files_go_to_the_folder_set_for_them() {
    let mut env = env();
    let mut lib = Library::default();
    let h = env.root.join("home");
    let (mut app, mut dep) = app(Kind::Binary);
    app.deployments = vec![dep.clone()];
    let plan = |env: &Env, lib: &Library, app: &App, dep: &Deployment| {
        let s = player(env, "tool.tar.gz", true);
        build(&PlanContext { dirs: &env.dirs, library: lib }, app, dep, &remote("tool.tar.gz", "v1"), &s)
    };
    let (placed, r) = apply(&ready(plan(&env, &lib, &app, &dep).unwrap()), &stops(&env));
    r.unwrap();
    assert!(h.join("lib/yoink/tool/tool").is_file());
    dep.installed = Some(installed("v1", placed));
    app.deployments = vec![dep.clone()];
    lib.apps = vec![app.clone()];

    // Another folder: the next update moves it, link and all.
    env.dirs.apps = h.join("sync/apps").display().to_string();
    let (placed, r) = apply(&ready(plan(&env, &lib, &app, &dep).unwrap()), &stops(&env));
    r.unwrap();
    let home = h.join("sync/apps/tool");
    assert!(home.join("models/rife/flownet.bin").is_file());
    assert_eq!(h.join("bin/tool").canonicalize().unwrap(), home.join("tool").canonicalize().unwrap());
    assert!(!h.join("lib/yoink").exists());
    dep.installed = Some(installed("v1", placed));

    // Where the link or the kept archive goes, it would replace them; also
    // by another path to the same folder.
    std::os::unix::fs::symlink(h.join("bin"), h.join("bin-link")).unwrap();
    for bad in ["bin", "bin-link", "packages"] {
        env.dirs.apps = h.join(bad).display().to_string();
        let Err(e) = plan(&env, &lib, &app, &dep) else { panic!("{bad} was accepted") };
        assert!(e.to_string().contains("App files"), "{e}");
    }
    // Beside other apps is fine.
    env.dirs.apps = h.join("Applications").display().to_string();
    ready(plan(&env, &lib, &app, &dep).unwrap());
}

#[test]
fn documentation_does_not_make_a_folder_needed() {
    let env = env();
    let lib = Library::default();
    let ctx = PlanContext { dirs: &env.dirs, library: &lib };
    let (app, dep) = app(Kind::Binary);
    let s = staged(
        &env,
        "rg.tar.gz",
        &[
            ("rg/tool", elf(true), 0o755),
            ("rg/doc/tool.1", b"man".to_vec(), 0o644),
            ("rg/complete/_tool", b"zsh".to_vec(), 0o644),
            ("rg/VST3/Tool.vst3/Contents/x.so", elf(false), 0o644),
        ],
    );
    let t = ready(build(&ctx, &app, &dep, &remote("rg.tar.gz", "v1"), &s).unwrap());
    assert!(!t.actions.iter().any(|a| matches!(a, Action::Link { .. })));
    assert!(t.new_files.contains(&env.root.join("home/bin/tool")));
}

#[test]
fn an_additional_download_is_only_saved() {
    let env = env();
    let mut lib = Library::default();
    let h = env.root.join("home");
    let (mut app, first) = app(Kind::Binary);
    let mut extra = first.clone();
    extra.id = "2".into();
    extra.extra = true;
    // An earlier Yoink spread it over the bin folder.
    write(&h.join("bin/ffmpeg"), b"x", 0o755);
    extra.installed = Some(installed("v0", vec![h.join("bin/ffmpeg")]));
    app.deployments = vec![first, extra.clone()];
    lib.apps = vec![app.clone()];
    let ctx = PlanContext { dirs: &env.dirs, library: &lib };
    for kind in [Kind::AppImage, Kind::Binary, Kind::Plugin] {
        extra.kind = kind;
        let mut s = player(&env, "full.tar.gz", true);
        s.unpacked = None;
        s.contents = Contents::default();
        let t = ready(build(&ctx, &app, &extra, &remote("full.tar.gz", "v1"), &s).unwrap());
        assert_eq!(t.new_files, vec![h.join("packages/tool/full.tar.gz")]);
        apply(&t, &stops(&env)).1.unwrap();
        assert!(h.join("packages/tool/full.tar.gz").is_file());
        assert!(!h.join("bin/ffmpeg").exists());
    }
}
