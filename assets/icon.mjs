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

// Android 8 and newer shows the icon as two layers and crops them to the phone's shape (a circle, a rounded square),
// showing only the middle 72 of 108 units. So the tile's colour becomes a full background layer, and the drawing
// without its tile goes in the middle, small enough to stay whole even in a circle.
const res = 'android/app/src/main/res', svg = readFileSync('assets/icon.svg', 'utf8');
const defs = svg.match(/<defs>.*?<\/defs>/s)[0], art = svg.slice(svg.indexOf('</defs>') + 7, svg.lastIndexOf('</svg>')).replace(/^<rect[^>]*\/><rect[^>]*\/>/, '');
const k = 0.88, layer = (body) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 108 108" width="432" height="432">${defs}${body}</svg>`;
const front = join(tmp, 'front.svg'), back = join(tmp, 'back.svg');
writeFileSync(front, layer(`<g transform="translate(${54 - 32 * k} ${54 - 30 * k}) scale(${k})">${art}</g>`));
writeFileSync(back, layer('<rect width="108" height="108" fill="url(#b)"/>'));
const dens = { mdpi: 108, hdpi: 162, xhdpi: 216, xxhdpi: 324, xxxhdpi: 432 }, sizes = Object.values(dens);
const fg = png(front, sizes), bg = png(back, sizes);
for (const [d, s] of Object.entries(dens)) {
  writeFileSync(`${res}/mipmap-${d}/ic_launcher_foreground.png`, fg.find((p) => p.s === s).data);
  writeFileSync(`${res}/mipmap-${d}/ic_launcher_background.png`, bg.find((p) => p.s === s).data);
  // Phones that don't crop (and some launchers) use these whole: the icon with its own tile.
  for (const n of ['ic_launcher', 'ic_launcher_round']) copyFileSync(`${icons}/android/mipmap-${d}/${n}.png`, `${res}/mipmap-${d}/${n}.png`);
}
