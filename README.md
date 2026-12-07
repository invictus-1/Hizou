# Hizou 秘蔵

A fast, private library for your videos and images. It runs on Windows, keeps everything on your PC, and can bring a whole [Stash](https://github.com/stashapp/stash) library over: plays, counts, history, resume points, tags, markers, covers and previews.

- **Browse** by folder, or everything at once, sorted by date modified, created, added or played, and more. Folders stay where they are: nothing is imported or copied, and big galleries stay fast.
- **Watch** in the built-in player (mpv), with resume, hover previews and scene pictures, or open the file in [Dōga](https://github.com/invictus-1/Doga).
- **Tag** everything automatically: anime art, photos and videos, on your own graphics card. Search by tag, leave tags out with `-tag`, rename, merge or remove them, or select files and tag them yourself. In videos, each tag jumps to the moment it shows.
- **Compare** up to four images with zoom locked together, or two behind a slider.
- **Find duplicates**, even in another size, quality or format. Hizou picks the best one, and what you keep gets all the plays and favorites.
- **Find something**: save a search as a collection that fills itself, get more like what you're looking at, start a slideshow, or press R for a surprise.
- **Use your files anywhere**: drag them out or copy them into a chat, a website or a folder. Move them, or send them to the Recycle Bin, and their history stays.
- **Nine animated worlds** to open into: a storehouse, a shrine at night, a night train, the deep sea, a moon castle, a snowed-in inn, a neon city, a clockwork hall and a crimson manor. Pick one, or be surprised every time. They rest when you look away.
- **Private folders** stay out of sight behind a PIN, and F9 hides everything at once. This hides files inside Hizou; it doesn't encrypt them.
- **Your files stay where they are: they only move, or go to the Recycle Bin, when you ask.** If one goes missing, its history is kept.

## Install

Download `Hizou-Setup-<version>.exe` from [Releases](https://github.com/invictus-1/Hizou/releases/latest) and run it. It installs for your account only, with no administrator rights. The library lives in `%APPDATA%\Hizou`, and neither updating nor uninstalling touches it.

## Updates

Twice a day, Hizou asks GitHub whether there's a newer release. If there is, it downloads it, checks its signature, and shows an Update button. Nothing installs until you click it. Those requests, and downloading the tagger the first time you use it, are the only things Hizou uses the internet for. Turn them off, or check right away, in Settings.

## Build

Needs Node 22.15 or newer and Rust. Put `libmpv-2.dll` in `vendor/mpv/`, from the `mpv-dev-x86_64-*.7z` archive of [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases), and in `vendor/ort/` put `onnxruntime.dll`, `LICENSE` and `ThirdPartyNotices.txt` from the NuGet package [Microsoft.ML.OnnxRuntime.DirectML](https://www.nuget.org/packages/Microsoft.ML.OnnxRuntime.DirectML/1.24.4) with `DirectML.dll` and `LICENSE.txt` from [Microsoft.AI.DirectML](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4).

```
npm install
npm run setup
```

That makes `Hizou Setup.exe`. To publish a release, commit your changes and run `npm run release -- 0.3.0 "What changed"`. It needs the signing key in `%USERPROFILE%\.hizou-release\update.key`. Keep a backup of that key and never commit it: without it, installed copies can't accept new updates.

MIT licensed. See [THIRD_PARTY.md](THIRD_PARTY.md) for what the installer includes.
