# Building Hizou

You need Node 22.15 or newer, and Rust.

1. Put `libmpv-2.dll` in `vendor/mpv/`. It's in the `mpv-dev-x86_64-*.7z` archive of [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases).
2. Put these in `vendor/ort/`:
   - `onnxruntime.dll`, `LICENSE` and `ThirdPartyNotices.txt` from the NuGet package [Microsoft.ML.OnnxRuntime.DirectML](https://www.nuget.org/packages/Microsoft.ML.OnnxRuntime.DirectML/1.24.4)
   - `DirectML.dll` and `LICENSE.txt` from [Microsoft.AI.DirectML](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4)
3. Put `msvcp140.dll`, `msvcp140_1.dll`, `vcruntime140.dll` and `vcruntime140_1.dll` in `vendor/vcruntime/`. They're in Visual Studio 2022's `VC\Redist\MSVC\14.4x\x64\Microsoft.VC143.CRT` folder.
4. Run:

```
npm install
npm run setup
```

That makes `Hizou Setup.exe`. After changing dependencies, run `python tools/notices.py` to bring `licenses/libraries.txt` up to date.

## Releasing

Commit your changes, then run `npm run release -- 1.2.3 "What changed"`. It needs the signing key in `%USERPROFILE%\.hizou-release\update.key`. Keep a backup of that key and never commit it: without it, installed copies can't accept new updates.
