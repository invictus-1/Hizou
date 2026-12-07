# Building Hizou

You need Node 22.15 or newer, and Rust.

1. Put `libmpv-2.dll` in `vendor/mpv/`. It's in the `mpv-dev-x86_64-*.7z` archive of [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases).
2. Put these in `vendor/ort/`:
   - `onnxruntime.dll`, `LICENSE` and `ThirdPartyNotices.txt` from the NuGet package [Microsoft.ML.OnnxRuntime.DirectML](https://www.nuget.org/packages/Microsoft.ML.OnnxRuntime.DirectML/1.24.4)
   - `DirectML.dll` and `LICENSE.txt` from [Microsoft.AI.DirectML](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4)
3. Run:

```
npm install
npm run setup
```

That makes `Hizou Setup.exe`.

## Releasing

Commit your changes, then run `npm run release -- 1.2.3 "What changed"`. It needs the signing key in `%USERPROFILE%\.hizou-release\update.key`. Keep a backup of that key and never commit it: without it, installed copies can't accept new updates.
