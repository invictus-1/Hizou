# Third-party components

Hizou's own code is MIT-licensed (see `LICENSE`). The installer also ships:

| Component | Where | License |
| --- | --- | --- |
| **libmpv** (mpv, with FFmpeg, libplacebo, libass and friends), Windows build from [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake) | `libmpv-2.dll` | GPL-2.0-or-later. Sources: [mpv](https://github.com/mpv-player/mpv), build scripts: [mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake) |
| IBM Plex Sans and IBM Plex Mono | built into the app and the setup | SIL OFL 1.1 (`installer/ui/fonts/OFL.txt`) |

`libmpv-2.dll` isn't in this repository (see the README to build). Because the bundled libmpv is GPL, an installer that includes it is distributed under the GPL's terms. Hizou's MIT code is compatible with that, and its full source is here.
