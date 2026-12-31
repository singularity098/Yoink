# Yoink

**An ad-hoc package manager for apps, plugins and APKs published on GitHub.**

Add an app by its GitHub repository and Yoink fetches its newest build, from
**Releases** or from **Actions** (dev builds), and puts it where it belongs.
It runs on Linux (Rust, with a [Slint](https://slint.dev) interface) and on
Android (Kotlin and Jetpack Compose), in
[Chippy](https://github.com/singularity098/Chippy)'s dark style.

![Yoink's main window: twelve apps in two columns, each showing its repository, kind, source and version, all up to date](docs/screenshot.png)

## Downloads

No GitHub account needed:

- [Latest release](https://github.com/singularity098/yoink/releases/latest)
- [Development build](https://github.com/singularity098/yoink/releases/tag/dev): the newest code, less tested

Once installed, Yoink keeps itself up to date (see below).

## Features

- **Releases or Actions.** Follow tagged releases, pre-releases or the
  newest CI run of any workflow and branch. Runs of pull requests from forks
  are left out: their builds are not the repository's own.
- **It picks the right file.** Yoink lists what a release offers and picks
  the likeliest build for your computer. The file you pick becomes a pattern
  with its version numbers replaced by `*`, so later versions match. When
  several files match, the one with the shortest name is used.
- **You see the plan first.** Nothing changes until you click **Apply**.
- **No root needed.** Everything goes into folders in your home directory.
- **Updates and removals are exact.** Yoink records every file it puts in
  place. A file another of your apps or deployments also uses stays.
- **Yoink updates itself**, as one of your apps. The desktop app can also look once
  a day whether there's a newer build and show a notice: turn that off, pick
  development builds or check at once with Check Now in About.

## What it installs

| Kind | Where it goes |
| --- | --- |
| **AppImage** | Your AppImages folder (`~/Applications`). An AppImage inside a zip is unpacked and the zip discarded. The previous version is replaced. |
| **Binary** | A lone executable goes to your bin folder (`~/.local/bin`): a compiled program or, in a package without one, a script (a launcher starting with `#!`). A package laid out as `bin/`, `lib/`, `share/` is spread over your bin, lib and share folders. An app that comes with libraries, models or other data of its own is kept together (see below). The archive is kept in the packages folder, one subfolder per app (unless you turn that off). |
| **Plugin** | `.vst3`, `.lv2` and `.clap` plugins go to their own folders, replacing older versions. VST2 plugins are plain `.so` files, so you pick which ones once, at the first install. |
| **APK** | Saved to your APK folder for syncing to your phone, replacing the previous one. Installing it on the phone is up to you, or to Yoink for Android. |

Archives can be zip, tar (gz, xz, zst, bz2) or 7z. AppImages and binaries
can also get a `.desktop` entry: the one inside the AppImage or package,
pointed at where it was delivered, or one Yoink writes. Entries go to
`applications/` and their icons to `icons/` in your share folder
(`~/.local/share`), where desktops look for them.

**Apps that need their files.** When the executable comes with libraries or
with folders of data (Viddy's RIFE library and model, say), copying it alone
would break it. Yoink then puts its whole folder in
`~/.local/lib/yoink/<name>` (below your lib folder, or in the *App files*
folder you set, see below) and a link to the executable in your bin folder. An update replaces the folder whole, so keep
nothing of your own in it. The same goes for a package with the app beside its
own `bin/` and `lib/`: those are not spread over yours. (Yoink for Android
needs none of this: an APK carries its files itself.)

**File types.** With its desktop entry on, an app's file types are
registered too, so the file manager opens its files in it and shows their
icons: the shared-mime-info definitions an AppImage or package brings (an
XML `<mime-info>` file, as in `share/mime/packages`) go to
`~/.local/share/mime/packages` (below your share folder), each type's icon
(an image named after the type, `application-x-foo.svg`, or as the
definition says) to the `hicolor` icon theme there, and the desktop entry
keeps the `MimeType=` line saying which types the app opens. Once the plan
is applied, Yoink runs `update-mime-database`, `update-desktop-database`
and KDE's `kbuildsycoca6` (each if installed), so Dolphin and the file
dialogs know them at once. A removal takes the types away again. Yoink
doesn't make an app the default for a type another app already opens:
choose it with *Open With* or in System Settings → File Associations.

One app can have **several deployments**, for example a plugin and its
standalone build, a desktop app and its Android APK, or an app's phone and
Wear OS APKs, each from Releases or Actions. Each has its own line on the
app's card, unless it is an additional download (see below).

## How updating works

1. **Check for updates** (F5), then **Update all**, or **Update** one app.
2. Yoink downloads the builds into a cache, checks their SHA-256 (when the
   release publishes one), unpacks them and looks inside.
3. It shows a plan listing every file that will be downloaded, copied,
   replaced, kept or deleted. If a file Yoink didn't put there (or one that
   belongs to another app) would be overwritten, the plan flags it.
4. Only **Apply** changes anything.

**Force update** in an app's ⋮ menu reinstalls the current build.

### Actions builds

Pick a workflow (or *Any*) and a branch (or the default one). Yoink takes
the newest run that has your file:

- If a run is still going but your file is already uploaded (say the Linux
  build finished while Windows is still compiling), Yoink uses it.
- If your file isn't uploaded yet, Yoink uses the previous run and tells you
  a newer build is on its way. It then checks that one app again every
  minute, and says so when the new build is ready (for up to 6 hours, while
  Yoink's window is open; on Android, while Yoink is on screen). This needs a
  token: without one, the checks would use up GitHub's hourly allowance.
- A failed or cancelled run still offers the files its finished jobs
  uploaded (say the Linux build is fine but the macOS one failed), and Yoink
  tells you the run failed or was cancelled.

GitHub only allows Actions builds to be downloaded with a token (see below).

## Using it

- **Add** an app (Ctrl+N): type `owner/name` or paste the repository's URL,
  then pick the file.
- **Icons**: Yoink looks in the repository for an icon (preferring a square
  one) and falls back to the owner's avatar. An AppImage's own icon
  replaces it at the first update. In the app's edit dialog, *Choose…* uses
  an image of your own, the box below it takes an image's address (a PNG,
  JPEG or SVG; a GitHub page showing the file works too), *From repo* fetches the repository's icon again,
  and *Follow the repo* (on for newly added apps, off once you choose your
  own image) keeps it in step with the repository.
- **The list** shows each app's kind, source and version, with a status
  pill (up to date, update, not installed) and a note when a newer build is still
  in progress. It takes two columns when the window is wide enough.
- **Additional downloads**: a file that only goes along with an app (its
  Android APK, say) needn't have a line on the card. Choose *Add a
  download…* in the app's ⋮ menu, or *Add a download* in its edit dialog, and
  pick the file; the *Additional download* switch there turns a deployment
  into one, or back. It is only downloaded, never installed: the file is
  saved as it is to the packages folder (an APK to the APK folder), and
  replaced when the app's updates bring a new one. A small *+* and download icon next to
  the app's name marks an app that has them (coloured when one is new, red
  when one failed): click it to see how each stands, download it again, edit
  or remove it. **Force update** leaves them alone.
- **Sort** the list by date added, name, last updated, updates first or
  repository, optionally reversed. Yoink remembers your choice.
- **Groups** split the list into sections: *My groups* (yours, by type or
  however you like), *Developer* (the repository's owner, with nothing to
  set up) or *Not grouped*. *New group…* names one and ticks its apps; the
  pencil on its line renames it, changes what is in it or deletes it (its
  apps stay). An app's edit dialog has its group too. Each app is in one
  group at most, and a group with no apps goes away. Click a section's line
  to fold it away.
- **Keyboard**: the arrow keys, Page Up, Page Down, Home and End scroll the
  list and Options, and move through the files in the edit dialog and
  the lists that ask you to choose. Where several can be ticked, Space ticks.
- **Remove** an app: delete everything it put in place (you see the list
  first), or just stop managing it.
- **Options** (the gear, or `,`; either again to close) slide out from the right:
  - **GitHub**: your token.
  - **Folders**: where each kind of package goes, where apps that need their
    files are kept, a folder per app for the
    kept archives, and the KDE Plasma option described below.
  - **Updates**: check when Yoink starts, and simultaneous downloads (up to
    three apps at once when updating several).
  - **Look**: the theme (Iris, Ember, Abyss, Phosphor, Synthwave, Gold
    Leaf, Aurora, Blood Moon, Glacier, Graphite or Oxide), opening Options by
    resting the mouse on the window's edge, allowing only one instance (on
    by default: starting Yoink again brings its window to the front), and
    native Wayland.
  - **Yoink**: the version, and adding Yoink to your apps (or editing its
    entry, once it is there).
- **The window** remembers its size and position (and whether it was
  maximized) between runs. On native Wayland, where windows can't place
  themselves, only the size is kept.

### The GitHub token

Without a token, GitHub allows 60 requests an hour and no Actions
downloads. A **fine-grained token** with read access to *Contents* and
*Actions* is enough. For public repositories only, a **classic token with no
scopes** works too.

Yoink stores the token in your desktop's keyring (Secret Service). Where
there is no keyring, it uses `~/.config/yoink/token`, readable only by you.

Any program running as you can read an unlocked keyring, so give Yoink a
token that would be worth little to anyone else. Options warns when a token
can do more than Yoink needs:

- A warning about read access (a fine-grained token that can see private
  repositories, or classic `read:` scopes) can be dismissed. It comes back
  if you save a different token.
- A warning about write access stays.

GitHub doesn't say what a fine-grained token may write, so check yourself
that yours is read-only.

### Yoink updating itself

Add `singularity098/Yoink` as an app (or use Options → Yoink → *Add Yoink to
your apps*) and pick `Yoink-<version>-linux-x86_64.tar.gz`, from Releases or Actions builds.

It is installed as `yoink` in your bin folder, checked and updated with
everything else, and installed last. When it has been updated, **Restart
Yoink** appears in the toolbar. Replacing the running executable is safe.

The deployment's *Desktop entry* setting works like any other app's:
`yoink.desktop` and `yoink.svg` go to `applications/` and `icons/` in your
share folder and are removed with it.

### App files in a folder of your own (or a synced one)

Options → Folders → *App files* (or `yoink options apps ~/Sync/Apps`) sets
where the apps that need their files are kept, one subfolder each. Left
empty, that is `yoink/` in your lib folder. It can't be the folder the
app's link or kept archive goes to (bin or packages).

Apps already installed move there when they next update; *Force update*
(`yoink update APP --force`) moves one at once.

To share the folder between computers, set it on each and let your sync
program finish before installing or updating the same app on the next one.
Each computer has its own list of apps and its own links in the bin folder,
so install the app on each: the plan warns that the folder is already there,
and Apply replaces it with the same files. Deleting an app's files on one
computer deletes them from the synced folder, so for the others too; to stop
managing it on one only, keep its files. Files an app downloads by itself,
outside its own folder, are not Yoink's and stay where the app puts them.

Yoink for Android has no such setting: Android keeps an app's files inside
the installed APK. Its APK folder can be any folder you pick.

### A share folder in a synced folder (KDE Plasma)

Desktops only look for apps, file types and icons in `~/.local/share` and
the system's folders. To keep your share folder (and with it the app menu
entries, file types and icons Yoink writes) in a synced folder instead:

1. Set the share folder to a folder anywhere, for example `~/Sync/Yoink`.
2. Turn on Options → Folders → *Show the share folder's apps and file types
   in KDE Plasma*.

Yoink then writes `~/.config/plasma-workspace/env/yoink.sh`, which Plasma
runs at login, to add the share folder to the front of `XDG_DATA_DIRS`, so
Plasma finds the entries in its `applications/`, the file types in its
`mime/` and the icons in its `icons/`. It takes effect from the next login.

The script belongs to the computer, not to the synced settings, so turn it
on once on each computer. If the share folder changes, Yoink updates the
script to match.

## Command line

Everything the window does to your apps can also be done from a terminal
or a script. `yoink` with no arguments opens the window; with a command, it
does that and exits.

```
yoink list [--json]                     your apps and what each one installed
yoink info APP [--json]                 everything about one app
yoink check [APP...] [--json] [--exit-code]
yoink update [APP...] [--force] [--dry-run] [-y]
yoink add OWNER/REPO [DEPLOYMENT OPTIONS] [--name NAME] [--icon FILE|URL] [--group NAME]
          [--again] [--install] [-y]
yoink edit APP [--deployment ID | --new-deployment] [DEPLOYMENT OPTIONS] [--name NAME]
           [--icon FILE|URL] [--group NAME] [--follow-repo-icon | --no-follow-repo-icon]
yoink remove APP [--deployment ID] [--keep-files] [--dry-run] [-y]
yoink options [KEY [VALUE]]
yoink token [status | set | clear]
yoink probe OWNER/REPO [releases|pre|actions[:BRANCH]] [PATTERN]
yoink inspect FILE
yoink --plasma-status | --install-plasma-env | --remove-plasma-env
yoink --version | --help
```

- **APP** is an app's id (as `yoink list` shows it), its name or its
  repository (`owner/name` or the URL).
- **`check`** says what is new upstream, without downloading anything. With
  `--exit-code` it exits with 100 when updates are waiting, for scripts.
- **`update`** works as in the window: it downloads the builds, shows the
  plan, and changes nothing until you say yes. Without APPs it updates
  everything (and installs what is not installed yet). `--force`
  reinstalls the current build; `--dry-run` only shows the plan.
- **`add`** looks the repository up and, unless you give `--pattern`, picks
  the likeliest file, as the window does. `--install` installs it straight
  away. A repository already in the list is refused unless you give
  `--again` (or add a deployment with `yoink edit APP --new-deployment`).
- **`edit`** changes an app's name, group (`--group ""` takes it out of its
  group) or icon (and whether it follows the repository's icon), one of its deployments
  (`--deployment ID`, or the only one), or adds a deployment
  (`--new-deployment`).
- **`remove`** shows what it will delete first. `--keep-files` only stops
  managing the app; with `--deployment ID`, only that deployment goes.
- **`options`** lists the options; `yoink options bin ~/bin` sets one.
  Folders are full paths, or start with `~/`.
- **`token set`** reads the token from stdin (`yoink token set < file`), so
  it stays out of your shell's history.
- **`probe`** shows what a repository offers and which build a pattern
  would install, without downloading anything; **`inspect`** shows what
  Yoink finds inside a package.
- The `--…-plasma-…` options manage the KDE Plasma script described above.

Deployment options, for `add` and `edit`:

| Option | Sets |
| --- | --- |
| `--channel releases\|pre\|actions` | Releases, Releases with pre-releases, or Actions builds |
| `--workflow FILE`, `--branch NAME` | which Actions runs (any workflow and the default branch when left empty) |
| `--pattern GLOB` | the release asset or artifact to download (`*` and `?` match anything) |
| `--kind appimage\|binary\|plugin\|apk` | what it is (guessed from the file's name otherwise) |
| `--inner GLOB` | the file to use inside the package, when it holds several |
| `--vst2 GLOB` | a VST2 `.so` to install (repeat for more) |
| `--formats vst2,vst3,lv2,clap` | which plugin formats to install |
| `--install-name NAME` | the executable's name in your bin folder |
| `--desktop`, `--no-desktop` | whether to write a desktop entry |
| `--additional`, `--no-additional` | whether it is an additional download, only saved and not installed, shown as an icon by the app's name (for `edit`: an app needs a deployment of its own first) |

**In scripts:** a command that would change files asks first when run from a
terminal; elsewhere it needs `-y` (`--yes`), or it changes nothing and
fails. When an update needs a choice only you can make (which of several
AppImages in a package, which VST2 plugins), a terminal asks; a script
fails with the `yoink edit` command that settles it. `-q` (`--quiet`) hides
the progress. The exit status is 0 when all went well, 1 when anything
failed, and 100 from `check --exit-code` when updates are waiting.

```bash
# Update everything every night, logging what changed.
yoink update -y -q >> ~/yoink.log 2>&1

# Add an app and install it without questions.
yoink add someone/tool --kind binary --install -y
```

Commands that change your apps or options refuse to run while Yoink's
window is open, because the window would undo their changes when it next
saves. Close the window first (`list`, `info`, `check`, `probe` and
`--dry-run` are fine any time). A window opened while such a command runs
waits for it to finish.

Environment variables:

| Variable | Effect |
| --- | --- |
| `YOINK_HOME` | Keep the settings, library and cache in this folder. |
| `YOINK_WAYLAND` | `1` for native Wayland, `0` for XWayland. |
| `SLINT_BACKEND` | For example `winit-software` when OpenGL isn't available. |

## Files

| Path | Contents |
| --- | --- |
| `~/.config/yoink/settings.toml` | Settings |
| `~/.local/share/yoink/library.json` | Your apps, their deployments and what each one installed |
| `~/.cache/yoink/staging` | Downloads waiting for a plan to be applied |

## Building

```bash
cargo build --release
```

You need Rust 1.88 or newer and the fontconfig and xkbcommon development
packages (on Debian and Ubuntu, `libfontconfig-dev` and
`libxkbcommon-dev`). Skia renders by default; build with
`--no-default-features` to use femtovg instead.

```bash
cargo test
```

CI builds `Yoink-<version>-linux-x86_64.tar.gz` (holding the `yoink` binary) on Ubuntu 22.04, so it runs on distributions
with glibc 2.35 or newer.

## Android

`android/` holds Yoink for Android: a smaller Yoink, in the same look and
themes, that deals only in APKs and installs them itself.

- **Add** an app from Releases, pre-releases or Actions builds, as on the
  desktop. Yoink picks the APK for the phone's processor (`arm64-v8a`,
  `armeabi-v7a`, `x86_64`…, or a universal one). APKs inside zips (Actions
  artifacts, or zipped releases) are taken out.
- **Check for updates** (the refresh button, or pull down), **Update**,
  **Update all** and **Force update**. Yoink shows what it will download,
  checks the SHA-256 when the release publishes one, then hands the APK to
  Android's package installer.
- Android asks you to confirm the first install. On Android 12 and newer,
  updates of apps Yoink installed go through without asking. Android refuses
  an older version, or an APK signed with a different key than the
  installed app.
- **Downloads go on in the background**: switch to another app and Yoink
  keeps downloading and installing, with a notification showing the
  progress. An install that needs confirming waits for you to come back,
  and a notification says so.
- **Download all first** (an option): when updating several apps, download
  them all before installing any, so the installs come one after another at
  the end. **Simultaneous downloads** (another option) downloads up to three
  at once.
- **Remove** an app: uninstall it (Android asks), or just stop managing it.
- **Icons**: an app shows its own icon once installed, and until then the
  repository's (or the owner's avatar). In the app's edit screen, *Repository's*
  keeps the repository's icon even once installed, *Choose…* uses an image of your
  own, the box below takes an image's address (a PNG, JPEG or WebP: Android
  can't draw SVG files), and *From repo* fetches the repository's icon again. Unless you chose your
  own, the repository's icon is fetched again now and then, so it follows the repo.
- **Options**: the GitHub token (encrypted with a key in the Android
  Keystore; Options says whether GitHub takes it and warns, as on the desktop,
  when it can do more than Yoink needs), checking when Yoink opens, allowing
  failed Actions runs, the download options, the *Install unknown apps*
  permission, the APK folder, and the theme.
- **APK folder**: pick any folder (shared storage, an SD card, a synced or
  cloud folder) and Yoink also saves each APK it installs there, replacing
  that app's previous one. If saving fails, the install still goes ahead.
- **Additional downloads**: an app can also save other APKs of its repository
  to the APK folder without installing them, for a build that isn't for the
  phone (a Wear OS app, say). Choose *Add a download…* in the app's ⋮ menu or
  its edit screen and pick the file. They are checked
  and updated with the app, a new APK replacing the previous one. A small *+* and
  download icon next to the app's name marks an app that has them (coloured when
  one is new, red when one failed): tap it for the list. If one zip
  holds several APKs, *APK inside the zip* says which (`wear-*.apk`). The
  desktop has them too, and there they can be any kind of file, also only saved.
- **Download only** (a switch in the edit screen) does the same for an app you
  don't want on the phone at all. The desktop has no such switch, as it only
  ever saves APKs.
- **Sort** the list (the button above it) the same ways as on the
  desktop, optionally reversed.
- **Groups** work as on the desktop: by your own groups or by developer.
  Tap a section's line to fold it away, and its pencil to change it.
  The desktop's arrow keys for lists have no counterpart: lists scroll by touch.
- **Yoink updating itself**: add `singularity098/Yoink` and pick
  `Yoink-<version>-android-universal.apk`, from Releases or Actions builds.

<img src="docs/screenshot-android.jpg" alt="Yoink for Android: the app list with Sort, refresh and Options in the title bar, each app up to date" width="300">

Needs Android 8 or newer. Split APK bundles (`.apks`, `.xapk`) aren't
supported.

### Building for Android

```bash
cd android
```

```bash
./gradlew assembleRelease
```

```bash
./gradlew testDebugUnitTest
```

The APK is written to `app/build/outputs/apk/release/Yoink-<version>-android-universal.apk`:
the crate's version and the commit, as in `Yoink-0.1.0-3eeaca9-android-universal.apk`.
You need JDK 17 or newer and the Android SDK (platform 36), found through
`ANDROID_HOME` or `local.properties`.

### Signing

A release build is signed with the keystore named by `YOINK_KEYSTORE`, with
`YOINK_KEYSTORE_PASSWORD`, `YOINK_KEY_ALIAS` and `YOINK_KEY_PASSWORD`.

Without those, every build is signed with `android/yoink-dev.keystore`
(password `yoink-dev`). It is kept in the repository so every build, local
or from CI, has the same signature and installs over the previous one. CI
numbers each build's `versionCode` by run; local builds use 1.

The dev key is public, so anyone could sign an APK that Android would
accept as an update of a dev-signed Yoink. To have CI sign with a private
key, add these repository secrets:

- `ANDROID_KEYSTORE_BASE64`: the keystore, from `base64 -w0 yoink.jks`
- `ANDROID_KEYSTORE_PASSWORD`
- `ANDROID_KEY_ALIAS`
- `ANDROID_KEY_PASSWORD`

Make the keystore once and keep it safe:

```bash
keytool -genkeypair -keystore yoink.jks -alias yoink -keyalg RSA -keysize 4096 -validity 10000
```

Switching keys means uninstalling Yoink once, because Android refuses an
update signed with a different key.

## Licence

[MIT](LICENSE). The look and the icons come from Chippy; the Jost font is under
the SIL Open Font Licence. Slint is used under its Royalty-free licence.

<a href="https://slint.dev"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg">
  <img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" width="130">
</picture></a>

<p align="center">
  <sub>Yoink is free software by</sub><br><br>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/lunar-magma/lunar-magma-dark.svg">
    <img src="assets/lunar-magma/lunar-magma-light.svg" alt="Lunar Magma" width="200">
  </picture>
</p>
