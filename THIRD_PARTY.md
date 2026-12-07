# Third-party components

Hizou's own code is under the GPLv3 with additional terms (see `LICENSE` and `ADDITIONAL-TERMS.md`). The installer also ships:

| Component | Where | License |
| --- | --- | --- |
| **libmpv** (mpv, with FFmpeg, libplacebo, libass and friends), Windows build from [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake) | `libmpv-2.dll` | GPL-2.0-or-later. Sources: [mpv](https://github.com/mpv-player/mpv), build scripts: [mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake) |
| **ONNX Runtime** 1.24.4 and **DirectML** 1.15.4 (Microsoft) | `onnxruntime.dll`, `DirectML.dll` | MIT, and the DirectML license terms (both in the `licenses` folder where Hizou is installed) |
| **Microsoft Visual C++ runtime** 14.44 | `msvcp140.dll`, `msvcp140_1.dll`, `vcruntime140.dll`, `vcruntime140_1.dll` | Microsoft Visual Studio redistributable files |
| Rust and JavaScript libraries | built into the app and the setup | Each one's own, all in `licenses/libraries.txt` |
| IBM Plex Sans and IBM Plex Mono | built into the app and the setup | SIL OFL 1.1 (`installer/ui/fonts/OFL.txt`) |

The tagger downloads these models the first time it's used, from the [models-1](https://github.com/invictus-1/Hizou/releases/tag/models-1) release:

| Model | File | License |
| --- | --- | --- |
| [WD EVA02-Large Tagger v3](https://huggingface.co/SmilingWolf/wd-eva02-large-tagger-v3) by SmilingWolf, converted to half precision | `art.onnx` | Apache-2.0 |
| [JoyTag](https://huggingface.co/fancyfeast/joytag) by fancyfeast | `real.onnx` | Apache-2.0 |
| [anime_real_cls](https://huggingface.co/deepghs/anime_real_cls) (mobilenetv3_v1.4_dist) by deepghs | `kind.onnx` | OpenRAIL |

`libmpv-2.dll` isn't in this repository (see the README to build). It is GPL, like Hizou, and Hizou's full source is here. ONNX Runtime and DirectML only run in the tagger, a process of its own that doesn't load libmpv.
