# CLAUDE.md

Notes for Claude working on Yoink. See `README.md` for what the project is.

## Git workflow

- **Commit and push directly to `main`.** Don't create feature branches or open pull requests
  unless the owner asks for one.
- Claude Code setups (the web version especially) may create their own working branch for the
  session. Even then, don't use that branch: commit on `main` and push `main`
  (`git push origin HEAD:main`). Don't push the session branch.
- This is a solo project: branches and PRs add very little here and create unwanted overhead.

## Android and desktop parity

- The desktop app (Rust/Slint) and the Android app (`android/`, Kotlin/Compose) keep feature
  parity unless the owner asks otherwise. When you add or change a feature in one, do the same
  in the other in the same piece of work, without being asked, adapted to that platform's way
  of working (touch instead of mouse, a menu button instead of a right-click, and so on). A
  request that names one platform ("on Android, ...") still means both, unless it says the
  other shouldn't change.
- Leave a feature out of one only where that platform can't have it or the owner said so, and
  record the exception below (and in the README) so it isn't taken for a gap later. If it's
  unclear whether something belongs on both, ask.
- When finishing, say which platforms the change covers.
- Known, intended differences: Android Yoink deals only in APKs and installs them itself (no
  AppImages, binaries, plugins, desktop entries, file types or folders per kind, and one
  deployment per entry); the desktop has the command line, the keyring and window settings, and
  the update check.
  Everything about finding, picking, checking and updating builds, sorting, removing and the
  options that apply to both should match.

## Versions, builds and releases

(owner, 2026-12-23) The version is in `Cargo.toml`, the build is the `build.yml` run number (never
rename the file: that restarts the count; it is Android's `versionCode` too), the channel release, dev
or local (`APP_BUILD` / `APP_CHANNEL`); About shows them. CI publishes a passing main to the rolling
`dev` pre-release and a `v<version>` tag as a release (`.github/scripts/publish-release.sh`). Yoink updates
itself as an app in its own list; the desktop app also has the update check of the owner's other
apps (`src/update.rs`, owner, 2026-12-25; off by default in local builds; `update.json` in the
config dir): it only notifies and links. Everything about it is in the About dialog, with a Check
Now that checks at once. **Android has no update check.** Keep Actions artifact names.
Never create a version tag or release without asking.

## Lunar Magma, About and the licence

- Lunar Magma is the name the owner publishes this software under (owner, 2026-12-21). The About dialog shows its logo: on the desktop from the options (`ui/about.slint`), on Android from the end of the options. Everything about the app (version, credits, paths, disclaimers) is in the dialog: Settings has only the button, no About section around it (owner, 2026-12-21).
- The logo is three white layers in `assets/lunar-magma/` (moon, lunar, magma) that `LunarMagmaLogo` colours with the theme's paint; the README uses `lunar-magma-{dark,light}.svg` beside them.
- On Android it's drawn as paths in the theme's colours (`ui/LunarMagma.kt`).
- Yoink is MIT. The desktop app uses Slint under its Royalty-free licence, which asks for attribution: keep the "Made with Slint" badge in the README and the line in the About dialog.
