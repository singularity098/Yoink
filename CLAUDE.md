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
  deployment per entry); the desktop has the command line, the keyring and window settings.
  Everything about finding, picking, checking and updating builds, sorting, removing and the
  options that apply to both should match.
