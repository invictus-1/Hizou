// Makes the app icons from icon.svg, and from icon-small.svg where there's no room for detail: node assets/icon.mjs
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
const icons = 'src-tauri/icons', tmp = mkdtempSync(join(tmpdir(), 'hizou-icon-'));
const tauri = (...a) => execFileSync(process.execPath, ['node_modules/@tauri-apps/cli/tauri.js', 'icon', ...a], { stdio: 'ignore' });
const png = (svg, sizes) => { tauri(svg, '-o', tmp, ...sizes.flatMap((s) => ['-p', String(s)])); return sizes.map((s) => ({ s, data: readFileSync(join(tmp, `${s}x${s}.png`)) })); };
tauri('assets/icon.svg', '-o', icons);
const small = png('assets/icon-small.svg', [16, 20, 24, 32, 36, 40, 48, 72]).filter((p) => p.s < 72);
copyFileSync(join(tmp, '72x72.png'), icons + '/window.png'); // the window and the taskbar, set in lib.rs
copyFileSync(join(tmp, '32x32.png'), icons + '/32x32.png');
const big = png('assets/icon.svg', [64, 72, 96, 128, 256]);
const all = [...small, ...big], head = Buffer.alloc(6 + 16 * all.length);
head.writeUInt16LE(1, 2); head.writeUInt16LE(all.length, 4);
let at = head.length;
all.forEach(({ s, data }, i) => {
  const o = 6 + 16 * i;
  head[o] = head[o + 1] = s % 256; head.writeUInt16LE(1, o + 4); head.writeUInt16LE(32, o + 6); head.writeUInt32LE(data.length, o + 8); head.writeUInt32LE(at, o + 12);
  at += data.length;
});
writeFileSync(icons + '/icon.ico', Buffer.concat([head, ...all.map((p) => p.data)]));
