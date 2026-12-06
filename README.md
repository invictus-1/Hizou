# Hizou 秘蔵

A fast, private library for your videos and images. It runs on Windows, keeps everything on your PC, and can bring a whole [Stash](https://github.com/stashapp/stash) library over: plays, counts, history, resume points, tags, markers, covers and previews.

- **Browse** by folder, or everything at once, sorted by date modified, created, added or played, and more. Big libraries open in about a second.
- **Watch** in the built-in player (mpv), with resume, hover previews and scene pictures, or open the file in [Dōga](https://github.com/invictus-1/Doga).
- **Private folders** stay out of sight behind a PIN, and F9 hides everything at once. This hides files inside Hizou; it doesn't encrypt them.
- **Your files are never moved, changed or deleted.** If one goes missing, its history is kept.

## Install

Download `Hizou-Setup-<version>.exe` from [Releases](https://github.com/invictus-1/Hizou/releases/latest) and run it. It installs for your account only, with no administrator rights. The library lives in `%APPDATA%\Hizou`, and neither updating nor uninstalling touches it.

## Updates

Twice a day, Hizou asks GitHub whether there's a newer release. If there is, it downloads it, checks its signature, and shows an Update button. Nothing installs until you click it. Those requests are the only thing Hizou uses the internet for. Turn them off, or check right away, in Settings.

## Build

Needs Node 22.15 or newer and Rust. Put `libmpv-2.dll` in `vendor/mpv/`, from the `mpv-dev-x86_64-*.7z` archive of [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases).

```
npm install
npm run setup
```

That makes `Hizou Setup.exe`. To publish a release, commit your changes and run `npm run release -- 0.3.0 "What changed"`. It needs the signing key in `%USERPROFILE%\.hizou-release\update.key`. Keep a backup of that key and never commit it: without it, installed copies can't accept new updates.

MIT licensed. See [THIRD_PARTY.md](THIRD_PARTY.md) for what the installer includes.
