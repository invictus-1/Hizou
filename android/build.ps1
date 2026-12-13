# Builds Hizou for Android (arm64) and, with -Install, puts it on the phone over adb.
#
#   .\android\build.ps1 [-Release] [-Install] [-Run] [-Device <serial>]
#
# Needs: the engine in vendor\android\arm64-v8a (libmpv as in Doga: its android\engine.ps1
# makes it; FFmpeg from tools\phone-engine\ffmpeg.sh), the Android SDK with NDK 28.2 in %LOCALAPPDATA%\Android\Sdk, JDK 21 (Adoptium), Node, and
# Rust's aarch64-linux-android target.
param([switch]$Release, [switch]$Install, [switch]$Run, [string]$Device)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$here = $PSScriptRoot
$sdk = Join-Path $env:LOCALAPPDATA 'Android\Sdk'
$ndk = Join-Path $sdk 'ndk\28.2.13676358'
$bin = Join-Path $ndk 'toolchains\llvm\prebuilt\windows-x86_64\bin'
$env:ANDROID_HOME = $sdk
$env:ANDROID_NDK_HOME = $ndk
$jdk = Get-ChildItem 'C:\Program Files\Eclipse Adoptium' -Directory -Filter 'jdk-21*' | Select-Object -First 1
if ($jdk) { $env:JAVA_HOME = $jdk.FullName }
$adb = Join-Path $sdk 'platform-tools\adb.exe'
$engine = Join-Path $root 'vendor\android\arm64-v8a'
if (-not (Test-Path (Join-Path $engine 'libmpv.so'))) { throw "no engine in ${engine}" }
if ($Release) {
    # the release key stays outside the repo (see app\build.gradle.kts)
    $key = if ($env:HIZOU_ANDROID_KEYSTORE) { $env:HIZOU_ANDROID_KEYSTORE } else { Join-Path $env:USERPROFILE '.hizou-release\android-release.jks' }
    if (-not (Test-Path $key) -or -not (Test-Path ($key -replace '\.jks$', '.pass'))) { throw "no release key at ${key} (and its .pass beside it)" }
}

# 1. the pages
Push-Location $root
try {
    npm run build:phone --silent
    if ($LASTEXITCODE -ne 0) { throw 'the pages failed' }
} finally { Pop-Location }

# 2. the Rust half, which holds the pages. Tauri writes the Kotlin that belongs to it.
$kotlin = Join-Path $here 'app\src\main\java\app\hizou\library\generated'
New-Item -ItemType Directory -Force $kotlin | Out-Null
$env:WRY_ANDROID_PACKAGE = 'app.hizou.library'
$env:WRY_ANDROID_LIBRARY = 'hizou_lib'
$env:WRY_ANDROID_KOTLIN_FILES_OUT_DIR = $kotlin
$env:CC_aarch64_linux_android = Join-Path $bin 'aarch64-linux-android28-clang.cmd'
$env:AR_aarch64_linux_android = Join-Path $bin 'llvm-ar.exe'
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $env:CC_aarch64_linux_android
# no user names from this PC in what ships
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~", "--remap-path-prefix=$root=hizou", '-Clink-arg=-Wl,-z,max-page-size=16384' -join [char]0x1f
# outside this folder: the NDK's linker can't open paths with Japanese characters in them
$target = Join-Path $env:USERPROFILE '.hizou-build\android'
cargo build --release --lib --features tauri/custom-protocol --target aarch64-linux-android --target-dir $target --manifest-path (Join-Path $root 'src-tauri\Cargo.toml')
if ($LASTEXITCODE -ne 0) { throw 'cargo failed' }
$meta = cargo metadata --format-version 1 --manifest-path (Join-Path $root 'src-tauri\Cargo.toml') | ConvertFrom-Json
$tauri = Split-Path -Parent ($meta.packages | Where-Object name -eq 'tauri').manifest_path
[IO.File]::WriteAllText((Join-Path $here 'tauri.path'), ((Join-Path $tauri 'mobile\android') -replace '\\', '/'))

$jni = Join-Path $here 'app\src\main\jniLibs\arm64-v8a'
New-Item -ItemType Directory -Force $jni | Out-Null
Copy-Item (Join-Path $engine '*.so') $jni -Force
Copy-Item (Join-Path $target 'aarch64-linux-android\release\libhizou_lib.so') $jni -Force
foreach ($f in Get-ChildItem $jni -Filter '*.so') {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($f.FullName))
    foreach ($n in "\$env:USERNAME\", "/$env:USERNAME/") { if ($text.IndexOf($n, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$($f.Name) holds a user name" } }
}

# 3. the APK
Push-Location $here
try {
    $task = if ($Release) { 'assembleRelease' } else { 'assembleDebug' }
    & .\gradlew.bat $task --console=plain -q
    if ($LASTEXITCODE -ne 0) { throw 'gradle failed' }
} finally { Pop-Location }
$kind = if ($Release) { 'release' } else { 'debug' }
$apk = Join-Path $here "app\build\outputs\apk\$kind\app-$kind.apk"
"{0}  {1:N1} MB" -f $apk, ((Get-Item $apk).Length / 1MB)

$to = if ($Device) { @('-s', $Device) } else { @() }
if ($Install -or $Run) {
    & $adb @to install -r --user 0 $apk  # not into a Secure Folder
    if ($LASTEXITCODE -ne 0) { throw 'adb install failed' }
}
if ($Run) {
    $name = if ($Release) { 'app.hizou.library' } else { 'app.hizou.library.test' }
    & $adb @to shell am start --user 0 -n "$name/app.hizou.library.MainActivity" | Out-Null
}
