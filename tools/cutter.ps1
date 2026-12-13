# Makes the part of FFmpeg that cuts videos (src-tauri/cut). It's linked into Hizou itself:
# vendor\cutter for Windows, vendor\cutter-android for phones.
#
#   .\tools\cutter.ps1 -Source <folder with FFmpeg 9.1's source>
#   .\tools\cutter.ps1 -Source <the same> -Android
#
# It only takes videos apart and puts them together again (and reads H.264 and HEVC a little, to know
# what's in a TS file). No encoders, no network, no files: Hizou does the reading and writing itself.
# Needs Visual Studio's C++ tools, Git for Windows (its bash) and the Android NDK, for its make.
# The FFmpeg in the Android app's playback engine can't write MP4 files, so the phone gets its own too.
param([Parameter(Mandatory)][string]$Source, [string]$Build, [switch]$Android)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root ($Android ? 'vendor\cutter-android' : 'vendor\cutter')
if (-not $Build) { $Build = "$env:USERPROFILE\.hizou-build\ffmpeg\" + ($Android ? 'android' : 'windows') }
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$make = Get-ChildItem "$env:LOCALAPPDATA\Android\Sdk\ndk\*\prebuilt\windows-x86_64\bin\make.exe" | Select-Object -Last 1
$git = (Get-Command git).Source
do { $git = Split-Path -Parent $git } until (-not $git -or (Test-Path "$git\usr\bin\bash.exe"))
$bash = Join-Path $git 'usr\bin\bash.exe'
foreach ($p in $vs, $make, $bash) { if (-not $p -or -not (Test-Path $p)) { throw "missing: $p" } }
cmd /c "`"$vs\VC\Auxiliary\Build\vcvars64.bat`" >nul && set" | ForEach-Object { $k, $v = $_ -split '=', 2; if ($v) { Set-Item "env:$k" $v } }
$clang = Join-Path $make.Directory.Parent.Parent.Parent.FullName 'toolchains\llvm\prebuilt\windows-x86_64\bin'
$cl = $Android ? $clang : (Split-Path -Parent (Get-Command cl).Source) # before Git's own "link"
New-Item -ItemType Directory -Force $Build, $out | Out-Null
# Built inside a copy: the NDK's make doesn't understand the paths Git's bash gives to a folder elsewhere.
Copy-Item "$Source\*" $Build -Recurse -Force
$env:MSYS2_PATH_TYPE = 'inherit'
$env:CHERE_INVOKING = '1'
# FFmpeg's checks name their own source file, and with it this PC's user. The compiler leaves the folder out.
if (-not $Android) { $env:CL = "-d1trimfile:$Build\" }
$sh = @'
set -e
export PATH="/usr/bin:$PATH"
export PATH="$(cygpath "$CL_DIR"):/usr/bin:$(cygpath "$MAKE_DIR"):$PATH"
cd "$(cygpath "$BUILD_DIR")"
if [ -n "$FOR_ANDROID" ]; then
  how=(
    --enable-cross-compile --target-os=android --arch=aarch64 --disable-asm --enable-pic
    --cc="clang --target=aarch64-linux-android28" --cxx="clang++ --target=aarch64-linux-android28" --ld="clang --target=aarch64-linux-android28"
    --host-cc="clang --target=x86_64-pc-windows-msvc" --host-ld="clang --target=x86_64-pc-windows-msvc"
    --ar=llvm-ar --nm=llvm-nm --ranlib=llvm-ranlib --strip=llvm-strip
    --extra-cflags="-fvisibility=hidden -ffunction-sections -fdata-sections"
  )
else
  how=(--toolchain=msvc --arch=x86_64 --disable-x86asm --extra-cflags="-MD -experimental:deterministic -Brepro")
fi
args=(
  "${how[@]}" --enable-static --disable-shared
  --disable-everything --disable-programs --disable-doc --disable-network --disable-autodetect --disable-debug
  --disable-avdevice --disable-avfilter --disable-swscale --disable-swresample
  --enable-demuxer=mov,matroska,mpegts
  --enable-muxer=mov,mp4,matroska,webm,mpegts
  --enable-parser=h264,hevc,av1,vp8,vp9,vvc,mpeg4video,mpegvideo,vc1,aac,aac_latm,ac3,dca,flac,mpegaudio,opus,vorbis
  --enable-decoder=h264,hevc,mpeg2video,mpeg4,aac,ac3,eac3,mp3
  --enable-bsf=aac_adtstoasc,h264_mp4toannexb,hevc_mp4toannexb,vvc_mp4toannexb,extract_extradata,vp9_superframe,vp9_superframe_split,av1_frame_merge,av1_frame_split
)
./configure "${args[@]}"
make -j"$(nproc)"
'@ -replace "`r", ''
$env:FOR_ANDROID = $Android ? '1' : ''; $env:CL_DIR = $cl; $env:MAKE_DIR = $make.DirectoryName; $env:BUILD_DIR = $Build
$script = Join-Path $Build 'go.sh'
[IO.File]::WriteAllText($script, $sh)
& $bash $script
if ($LASTEXITCODE -ne 0) { throw 'the build failed' }
foreach ($l in 'avformat', 'avcodec', 'avutil') {
    $file = $Android ? "lib$l.a" : "$l.lib"
    Copy-Item "$Build\lib$l\$file" "$out\$file" -Force
    New-Item -ItemType Directory -Force "$out\include\lib$l" | Out-Null
    Copy-Item "$Build\lib$l\*.h" "$out\include\lib$l" -Force
}
Copy-Item "$Build\libavutil\avconfig.h", "$Build\libavutil\ffversion.h" "$out\include\libavutil" -Force
Copy-Item "$Build\COPYING.LGPLv2.1" "$out\LICENSE.txt" -Force
Get-ChildItem $out -File | Select-Object Name, @{ n = 'MB'; e = { [math]::Round($_.Length / 1MB, 1) } } | Format-Table -AutoSize
