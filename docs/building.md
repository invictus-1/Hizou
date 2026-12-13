# Building Hizou

You need Node 22.15 or newer, and Rust.

1. Put `libmpv-2.dll` in `vendor/mpv/`. It's in the `mpv-dev-x86_64-*.7z` archive of [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases).
2. Put these in `vendor/ort/`:
   - `onnxruntime.dll`, `LICENSE` and `ThirdPartyNotices.txt` from the NuGet package [Microsoft.ML.OnnxRuntime.DirectML](https://www.nuget.org/packages/Microsoft.ML.OnnxRuntime.DirectML/1.24.4)
   - `DirectML.dll` and `LICENSE.txt` from [Microsoft.AI.DirectML](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4)
3. Put `msvcp140.dll`, `msvcp140_1.dll`, `vcruntime140.dll` and `vcruntime140_1.dll` in `vendor/vcruntime/`. They're in Visual Studio 2022's `VC\Redist\MSVC\14.4x\x64\Microsoft.VC143.CRT` folder.
4. Download the source of [FFmpeg 9.1](https://ffmpeg.org/releases/) and run `.\tools\cutter.ps1 -Source <its folder>`. That makes the small part of FFmpeg that cuts videos, in `vendor/cutter/`. It needs Visual Studio's C++ tools, Git for Windows and the Android NDK (for its `make`).
5. Run:

```
npm install
npm run setup
```

That makes `Hizou Setup.exe`. After changing dependencies, run `python tools/notices.py` to bring `licenses/libraries.txt` up to date.

## Releasing

Commit your changes, then:

1. Run `npm run release -- 1.2.3`. It sets the version, builds and checks `release/Hizou-Setup-1.2.3.exe`, and commits.
2. Test that setup and sign it, which makes `Hizou-Setup-1.2.3.exe.sig` beside it. The signing key is locked with a password and never in this repository. Keep a backup of it: without it, installed copies can't accept new updates.
3. Run `npm run release -- 1.2.3 "What changed"`, or with a file that has the notes. It checks the signature and publishes.

## Android

You also need Android Studio (its SDK, NDK and Java) and the Rust target `aarch64-linux-android`. Put the engine (libmpv with FFmpeg, built with [mpv-android](https://github.com/mpv-android/mpv-android)'s build scripts) in `vendor/android/arm64-v8a/`. Build its FFmpeg once more with `tools/phone-engine/ffmpeg.sh`, which adds the phone's encoders, and copy that over it. Then run `.\tools\cutter.ps1 -Source <FFmpeg's folder> -Android` for the part that cuts videos (`vendor/cutter-android/`). Then, in PowerShell:

```
.\android\build.ps1             # a test build, "Hizou test", which sits beside the real app
.\android\build.ps1 -Release    # the release, signed with the Android release key
```

The release key never goes in this repository: `%USERPROFILE%\.hizou-release\android-release.jks` (PKCS12, alias `hizou`), with its password in `android-release.pass` beside it, or wherever `HIZOU_ANDROID_KEYSTORE` points. Keep a backup of both files: an update only installs over an APK signed with the same key. Attach the APK to the release of the same version as `Hizou-<version>.apk`.
