// Makes the one-file installer: the setup program with Hizou's files compressed onto its end.
//   [setup exe][zstd of every file, one after another][file list, JSON][setup exe size, 8 bytes][list size, 4 bytes][HIZOUPK1]
// The uninstaller is only the first part, so it stays small.
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { constants, zstdCompressSync } from 'node:zlib';

const root = new URL('..', import.meta.url);
const read = (p) => readFileSync(new URL(p, root));
const files = [
  ['Hizou.exe', read('src-tauri/target/release/hizou.exe')],
  // opens encrypted files without Hizou
  ['Hizou Rescue.exe', read('src-tauri/target/release/hizou-rescue.exe')],
  ['libmpv-2.dll', read('vendor/mpv/libmpv-2.dll')],
  ['player/player.lua', read('src-tauri/player/player.lua')],
  // what the tagger runs on
  ['onnxruntime.dll', read('vendor/ort/onnxruntime.dll')],
  ['DirectML.dll', read('vendor/ort/DirectML.dll')],
  // Microsoft's C++ runtime, which onnxruntime.dll needs and a fresh Windows does not have
  ...['msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll'].map((f) => [f, read(`vendor/vcruntime/${f}`)]),
  ['licenses/Hizou.txt', read('LICENSE')],
  ['licenses/Hizou additional terms.txt', read('ADDITIONAL-TERMS.md')],
  ['licenses/Third party.txt', read('THIRD_PARTY.md')],
  ['licenses/libraries.txt', read('licenses/libraries.txt')],
  ['licenses/IBM Plex.txt', read('installer/ui/fonts/OFL.txt')],
  ['licenses/onnxruntime.txt', read('vendor/ort/LICENSE')],
  ['licenses/onnxruntime-third-party.txt', read('vendor/ort/ThirdPartyNotices.txt')],
  ['licenses/DirectML.txt', read('vendor/ort/LICENSE.txt')],
];
const setup = read('src-tauri/target/release/hizou-setup.exe');
const list = Buffer.from(JSON.stringify(files.map(([name, data]) => ({ name, size: data.length, sha256: createHash('sha256').update(data).digest('hex') }))));
const packed = zstdCompressSync(Buffer.concat(files.map((f) => f[1])), { params: { [constants.ZSTD_c_compressionLevel]: 19, [constants.ZSTD_c_checksumFlag]: 1 } });
const tail = Buffer.alloc(12);
tail.writeBigUInt64LE(BigInt(setup.length), 0);
tail.writeUInt32LE(list.length, 8);
const out = Buffer.concat([setup, packed, list, tail, Buffer.from('HIZOUPK1')]);
writeFileSync(new URL('Hizou Setup.exe', root), out);
console.log(`Hizou Setup.exe: ${(out.length / 1048576).toFixed(1)} MB`);
