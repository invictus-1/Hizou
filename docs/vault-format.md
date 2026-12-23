# Hizou's vault, version 1

How Hizou encrypts things, exactly enough to write another program that opens them. The code is in
`src-tauri/src/vault.rs` (files and keys), `src-tauri/src/vfs.rs` (the library) and
`src-tauri/src/secure.rs` (what happens when).

**Version 1 stays readable for good.** `tests/vault-1` is a sample made on the day it was introduced,
and the tests open it with every build. A later version may write something else, with a higher number.
Numbers are little endian. Text is UTF-8.

## What's where

| File | What it is |
| --- | --- |
| `<vault folder>\files\ab\ab….hzv` | One encrypted file. The name is random. |
| `<vault folder>\vault.key` | The master key, sealed. The same file is in `%APPDATA%\Hizou` and its `backups` folder. |
| `<vault folder>\places.hzi`, `places.old.hzi` | Where the files are now that were moved into the vault one by one, and the list before that one. Not there before the first. |
| `%APPDATA%\Hizou\library.vdb`, `auto.vdb`, `backups\*.vdb` | The library, encrypted SQLite databases. |
| `%APPDATA%\Hizou\vault.list` | The newest list of places, and what else a backup of the library can't know. |
| `%APPDATA%\Hizou\media\*\*.hzp` | Covers and previews. |
| `%APPDATA%\Hizou\library.db` | An empty database that says version 1000, so an older Hizou asks for an update. |

## Keys

- The **master key** is 32 random bytes, and the **vault id** is 16. Both are made once.
- `vault.key` is JSON. It holds the vault id and the master key sealed twice: `password` and `recovery`.
  - The password (or the recovery key: 24 capital letters and digits, without dashes, O as 0, I and L as 1)
    goes through **Argon2id** (version 0x13) with `salt` and `cost` = [memory in KB, rounds, lanes].
    Hizou writes 262144, 3, 1. The result is 32 bytes.
  - That key opens `sealed` with **AES-256-GCM**, `nonce`, and as associated data the words
    `hizou password` or `hizou recovery` followed by the vault id.
  - `turn` goes up when the password changes. Of several copies, the highest one is the newest.
    An older copy still opens with the older password.
  - `proof` is an HMAC-SHA256 with the key `key file`, over format (4 bytes), vault id, `turn` (8 bytes) and
    both sealed copies as they are in an encrypted file (88 bytes each). It tells a file that Hizou wrote
    from one that was changed. A file without a good proof still opens if there's nothing better.
- Every other key comes from the master key with **HKDF-SHA256**: salt = vault id, info = `hizou ` + purpose + a zero byte + id.

| Purpose | Id | Used for |
| --- | --- | --- |
| `file` | the file's id | what's in an encrypted file |
| `key file` | none | the proof in `vault.key` |
| `details` | the file's id | its name, date and hash |
| `picture` | its name, such as `cover/12.jpg` | covers and previews |
| `database`, `database log`, `database scratch` | none | the library, its journal and write-ahead log, and what SQLite puts aside while working |

## An encrypted file (.hzv)

| Offset | Bytes | What |
| --- | --- | --- |
| 0 | 8 | `HIZOUVLT` |
| 8 | 4 | version, 1 |
| 12 | 4 | size of a piece, 65536 |
| 16 | 16 | file id |
| 32 | 16 | vault id |
| 48 | 4 | length of everything up to the first piece, a multiple of 4096 |
| 52 | 88 | the recovery copy of the master key: cost (3 × 4), salt (16), nonce (12), sealed (48) |
| 140 | 12 | nonce of the details |
| 152 | 4 | length of the details |
| 156 | … | the details: JSON, AES-256-GCM with the bytes 0 to 156 as associated data. Then zeros. |

After that come the pieces. Each is up to 65536 bytes of the file, encrypted with AES-256-GCM, with its
16 byte tag behind it. The nonce is four zero bytes and the piece's number (8 bytes, from 0). Each file
has its own key, so no nonce is used twice.

The details say where the file was (`path`, `root`), its `size`, `mtime` and `btime` in milliseconds
since 1970, and the `sha256` of all of it. Cutting pieces off the end is noticed because the size is
among the sealed details. Pieces can't be moved around, because the number is part of the nonce.

Because the recovery copy is in every file, **one encrypted file and the recovery key are enough** to
get that file back.

## A picture (.hzp)

`HIZOUPIC`, a 12 byte nonce, then the picture with AES-256-GCM. The associated data is `HIZOUPIC`. The
key belongs to the picture's name, so two can't be swapped.

## The list of places (places.hzi)

The vault has folders of its own, for files that were moved into it one by one. They're on no disk, and an
encrypted file never changes, so it only knows where it was first. This list says where each is now. It's
written like a picture with the name `places`, and it's JSON inside:

- `turn` goes up each time. Of the two lists, the highest one that opens counts.
  If `places.hzi` doesn't open, Hizou doesn't rely on the older one to say what's hidden.
- `folders` has every folder, also the empty ones, such as `Trips/Japan`.
- `hidden` has the ones that only show with the PIN. The PIN itself is never in here.
- `files` goes from an encrypted file's name (`….hzv`) to where it is: `Trips/Japan/sea.jpg`.

Without the list nothing is lost but the newer names and folders: each file still says where it came from.
Files that were made in there, such as an edited copy, have `<Vault>\Trips\sea.jpg` as their `path`
(`/<Vault>/Trips/sea.jpg` on a phone), which can't be a real folder.

## The list beside the library (vault.list)

Written like a picture with the name `beside`, before any list in a vault folder. It's only for the library
it's beside: after an older backup of that was put back, it says which folders were hidden since, without
waiting for a drive that's away. `places` is the list of places, `dirs` has the vault folders and `now` the
one for new files, `pin` is the PIN as the library keeps it (Argon2id), and `private` has the ordinary folders
that only show with it. `came` has the files in hidden folders that were in an ordinary one first: their number in
the library, which of the folders in `from` they were in, their size and time there, and where their encrypted file
is (which of `dirs`, and its name). `run` is the number in `vault.run` beside it, which goes up each time Hizou
opens the library. The list only counts with the same number, and not while `vault.list.old` is there: that file
says that a newer list couldn't be written. Losing it loses nothing: Hizou reads the lists in the vault folders then, and hides
the vault's folders until it has read all of them.

## The library (.vdb)

An ordinary SQLite database in which every 16 byte block is encrypted with **AES-256-XTS**. That hides
what's in it, and changing it without the key only gives damage, which SQLite notices as any other. It
doesn't prove that nobody put back an older copy of it. The library and its backups share these keys, so
someone who has several of them can see which blocks stayed the same, but not what's in them.

The keys for these are 64 bytes: the first half is the data key, the second half the tweak key. A sector is
512 bytes, and its number is the place in the file divided by 512.

## What this protects from, and what not

Someone who has the drives, the PC while it's off, a stolen backup or access to the folders sees random
bytes: how many files there are and how big they are, but not what they are or what they're called.
The small pictures beside the library have numbers for names. So one can also see how many videos and pictures
there are, in which order they came, and how many pictures were edited, when, and what kind of file they were.
A kept earlier version has its picture's own date.

It doesn't protect from:
- software that watches the PC while the gates are open, such as a keylogger
- a PC that hibernates while Hizou is open: Windows writes the memory to the drive then. Close Hizou first
- someone who reads the PC's memory after the password was given. The keys stay there until Hizou
  closes, also with the gates shut (F9).
- what was readable before. Deleted originals can be recoverable for a while, above all on an SSD, and
  Windows keeps small pictures of what Explorer has shown. BitLocker covers both.
- losing the password and the recovery key. There is no third way in.
