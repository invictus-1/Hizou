![Hizou](docs/banner.svg)

<div align="center">

<img src="assets/icon.svg" width="144" alt="">

# Hizou 秘蔵

**All your images and videos in one fast, beautiful, private app.**<br>
A free, open-source alternative to Eagle and Stash for Windows and Android.

### [⬇ Download for Windows or Android](https://github.com/invictus-1/Hizou/releases/latest)

Free · No account · Nothing leaves your device

[Install](#install) · [Build from source](docs/building.md)

**Want the whole suite?** [Get Seikatsu](https://github.com/invictus-1/Seikatsu/releases/latest): one installer for every app, and it keeps them up to date.

<img src="docs/hizou.webp" width="900" alt="Hizou opening into different animated worlds, then into the library">

</div>

## Why Hizou

- ⚡ **Fast with huge collections.** In our test with 220,000 files, it opened in under 2 seconds.
- 📁 **Your files stay put.** Add your folders and browse. Nothing is copied or imported. A folder shows what's in its subfolders too, and you can leave some of them out.
- 🏷️ **It tags everything for you.** Art, anime, photos and videos, on your own graphics card.
- 👯 **It finds duplicates,** even in another size, quality or format, and picks the best one to keep.
- 🎬 **It plays your videos,** with resume, hover previews and tags that jump to the right moment.
- ✏️ **Edit your pictures,** even encrypted ones, on the PC and the phone: crop and turn, light and colour, drawing and blur. The picture as it was is kept for 30 days, so you can bring it back.
- ✂️ **Cut your videos,** on the PC and the phone: trim, take a part out, turn and join them without losing any quality. Or crop them, change the speed and the volume, and make them smaller.
- 🗑️ **A Bin.** Encrypted files you delete stay encrypted and wait there for 30 days, and so do earlier versions of edited pictures. Ordinary files go to the bin of Windows or Android.
- 🗂️ **Open several at once.** Middle-click videos and each waits in its own tab, which works like a browser's: drag it along, close it with the wheel, open a closed one again. A tab you go to waits until you press play, unless you'd rather have it play at once. Autoplay goes on to the next when one ends, and Repeat starts the same one again.
- 🧱 **The wall.** Press W and every video in sight plays its preview at once.
- 🎞️ **Look ahead.** A strip of little pictures under the video shows what's coming. Scroll along it, and click one to go there. The mouse wheel over the video goes through it, without a click.
- 🔒 **It's private.** Put a password on the gates, or folders behind a PIN. F9 hides everything at once.
- 🔐 **Encrypt it, if you want.** 256-bit AES with your password, for the library and for each folder you choose. Or pick single files and put them in the vault, with folders of its own.
- 🌏 **English, Deutsch, Español, Русский, 中文, 日本語 and 한국어.** In the language of Windows or your phone, or the one you choose in Settings.

## See it

| Browse in a grid, a flow or a list | Search by what's in the picture |
|:---:|:---:|
| <img src="docs/library.webp" alt="Colorful pictures in all shapes flowing together, with folders on the left"> | <img src="docs/search.webp" alt="A search for moon, with a cat picture tagged black cat, window and windowsill"> |
| **Jump to any moment in a video** | **Clean up duplicates** |
| <img src="docs/videos.webp" alt="A video's details, with scene pictures and tags that have times"> | <img src="docs/duplicates.webp" alt="Two copies of a picture side by side, one marked Keep and one Delete"> |

**Nine animated worlds to open into.** Pick a favorite, or get a different one every time.

<img src="docs/worlds.webp" alt="The nine worlds: storehouse, shrine at night, night train, deep sea, moon castle, snowed-in inn, neon city, clockwork and crimson manor">

**Lock the whole app.** Set a password, and every world gets a lock of its own.

<img src="docs/gates.webp" alt="Four closed gates with a password field: a brass padlock, a wooden shrine plaque, a train ticket and a submarine hatch">

**Also in there:** smart collections that fill themselves, More like this, side-by-side compare, slideshows, Surprise me, and dragging files straight into other apps.

## Coming from Stash or Eagle?

**Stash:** Hizou brings your library over, with plays, counts, history, resume points, tags, markers, covers and previews. Your Stash stays as it is.

**Eagle:** there's nothing to import. Eagle keeps a second copy of every picture; Hizou just opens the folders you already have and tags what's in them. Tags you made in Eagle don't come over.

| | Hizou | Stash | Eagle |
|---|---|---|---|
| **What it is** | Desktop app | Server you open in a browser | Desktop app |
| **Your files** | Stay where they are | Stay where they are | Copied into its library |
| **Automatic tags** | From the picture itself, built in | From file names and online databases | Through plugins |
| **Price** | Free, open source | Free, open source | Paid once |
| **Runs on** | Windows, Android | Windows, macOS, Linux, Docker | Windows, macOS |

Both are great at things Hizou doesn't do. Stash looks up performers and studios, and its library opens in your phone's browser. Eagle saves from your browser and opens lots of design formats.

## Install

1. Download `Hizou-Setup` from the [latest release](https://github.com/invictus-1/Hizou/releases/latest) and run it. It doesn't need administrator rights: Hizou, its setup and its uninstaller don't start with "Run as administrator", and ask you to open them normally.
2. If Windows says it protected your PC, click **More info**, then **Run anyway**. That shows up because the installer isn't signed with a paid certificate.
3. Pick your folders, or bring over your Stash library.

Made for Windows 11. It should also run on 64-bit Windows 10. Automatic tagging is optional and downloads about 1 GB the first time.

## On your phone

<img src="docs/shrine-phone.png" width="240" alt="Shrine at night on a phone with a sample library">

Hizou for Android keeps your phone's photos and videos private, the same way as on your PC.

- **Your phone's own folders.** For each one, choose: leave it as it is, add an encrypted copy, or keep it only in Hizou and remove the originals. Originals go to Android's bin first if you like, where they stay for 30 days.
- **Your PC's library.** Copy an encrypted vault from your PC to the phone, and Hizou opens it with your password. On the phone it's only read, never changed.
- **Like a gallery.** Swipe sideways through pictures and videos, swipe down to close, and hold a picture to select several.
- **A vault for single files.** Select some and tap **To vault**. The vault has its own folders, and any of them can be hidden until you type your PIN.
- **The same gates.** A password with a recovery key, and the worlds you know from the PC. Your fingerprint can open them too, if you turn that on.
- **Editing by touch,** for pictures and videos, with the same tools as on the PC.

To install it, open `Hizou-<version>.apk` from the [latest release](https://github.com/invictus-1/Hizou/releases/latest) on your phone. Your browser or file manager asks once whether it may install apps. It needs Android 9 or newer on a 64-bit phone.

Hizou asks for **All files access**, so it can read your folders and keep its encrypted ones. It has **no internet permission at all**, so nothing can leave the phone. That also means it can't look for updates. To update, install the newer APK over it, and your library stays. Hizou blocks screenshots by default. If you allow screenshots on Android 9 to 12, an ordinary picture may briefly appear in recent apps. Leave screenshots off if you share your phone.

To refresh your PC library on the phone, copy a newer encrypted backup across.

## Good to know

- **Is it really private?** Yes. Hizou only goes online to check GitHub for updates, which you can turn off, and to download the tagger if you use it. Nothing about your library is sent.
- **Can it lose my files?** Files only move, or get deleted, when you ask. What you delete normally waits in a bin first: Hizou's own for encrypted files, or the one of Windows or Android.
- **Does the password or the PIN encrypt my files?** Not by themselves. They keep people out of Hizou, but your files are still normal files on your PC. For more, turn on **Maximum security** in the settings.
- **What does Maximum security do?** It encrypts your library. Then you choose for each folder: leave it as it is, add an encrypted copy, or keep it only in Hizou and remove the originals. An original only goes after its encrypted copy was read back and matched to the last byte. You can put everything back any time.
- **Why is Hizou waiting for another drive?** Its list may be the only record that a folder is private. Reconnect the drive before continuing. If you decide to go on without it, check which folders are hidden again before anyone else uses the PC.
- **What if I forget the password?** The recovery key you got when you set it opens Hizou too. If you encrypted your files and lose both, nobody can open them, and neither can we.
- **What if Hizou breaks or an update goes wrong?** Every vault folder has a small program in it, Hizou Rescue, that gets your files out with your password or recovery key, without Hizou. How the files are stored is [written down](docs/vault-format.md) too. A vault is still only one copy, so back it up to another drive. There's a button for that, and one to practise a rescue: it tries whether the backup really opens, and saves nothing.
- **What happens when I press F9 on Windows?** The same as Shut the gates: your library goes out of sight at once, a quick hide. If you opened an encrypted library, its keys stay in memory until you close Hizou. Close Hizou before your laptop sleeps or hibernates. **Close and lock** in the sidebar does that once everything that's running has a safe end.
- **What doesn't it protect from?** A virus that watches your PC while Hizou is open. Files you deleted before can sometimes be recovered for a while, and Windows keeps small previews of pictures it has shown.
- **Why don't videos play when the mouse is over them?** Those short clips need ffmpeg, a free program. To add it, type `winget install Gyan.FFmpeg` in Windows Terminal and restart Hizou. Automatic tags for videos and covers for a few rare picture formats, such as AVIF, need it too.
- **Does it run in the background?** No. When you close it, it's closed. On Android, a long job like encrypting goes on with a notice until it's done.

## Part of the 生活 Suite

<a href="https://github.com/invictus-1/Seikatsu/releases/latest"><img src="https://raw.githubusercontent.com/invictus-1/Seikatsu/main/docs/banner.svg" width="100%" alt="Seikatsu: one home for the whole suite"></a>

Hizou is one of the apps in the 生活 Suite. [**Seikatsu**](https://github.com/invictus-1/Seikatsu/releases/latest) is the hub: pick the apps you want, install them together, and update them all from one window. [See the whole suite](https://github.com/invictus-1/Seikatsu).

[Build it yourself](docs/building.md) · [GPLv3](LICENSE) with [additional terms](ADDITIONAL-TERMS.md) · [What the installer includes](THIRD_PARTY.md)

Hizou is free. Use it, change it and share it. If you share it, include the source code, keep the credits, and don't pass it off as your own. This page is its only home: if you paid someone for it, the money didn't go to the people who made it.
