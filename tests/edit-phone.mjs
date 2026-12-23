// Run as: node tests/edit-phone.mjs <folder with the phone helpers pd.mjs and own2.mjs>
// Editing on the phone, with real taps and swipes, on a made-up picture in "Hizou test photos/Edit".
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync } from 'node:fs'; import { tmpdir } from 'node:os'; import { join } from 'node:path'; import { pathToFileURL } from 'node:url';
const at = (f) => import(pathToFileURL(join(process.argv[2], f)));
const { ready, look, ok, end, T, sleep, adb, open, stop } = await at('own2.mjs'), { OUT, front, shot, swipe, key, raw } = await at('pd.mjs');
await ready(); console.log('the phone is ready');
const D = T + '/Edit', HERE = join(tmpdir(), 'hizou-edit-phone').replaceAll('\\', '/') + '/', PY = join(import.meta.dirname, 'edit-pics.py');
mkdirSync(HERE + 'epics', { recursive: true });
execFileSync('python', ['-I', PY, HERE + 'epics']);
adb('shell', `mkdir -p "${D}"`);
raw('push', HERE + 'epics/sea.jpg', D + '/edit-me.jpg');
const sum = () => adb('shell', `sha256sum "${D}/edit-me.jpg"`).slice(0, 64);
const size = () => { raw('pull', D + '/edit-me.jpg', HERE + 'epics/pulled.jpg'); return execFileSync('python', ['-I', PY, '--size', HERE + 'epics/pulled.jpg']).toString().trim(); };
const was = sum();
stop(); await sleep(900); let p = await open(); // an earlier run may have stopped in the editor
if (await p.run(`return !!document.querySelector('input[type=password]')`)) {
  for (const pw of ['moon rabbit 12', 'paper lantern 7']) {
    await p.fill('input[type=password]', pw); await p.run(`document.querySelector('input[type=password]').form?.requestSubmit() ?? document.querySelector('input[type=password]').closest('div').querySelector('button')?.click()`); await sleep(2500);
    if (!(await p.run(`return !!document.querySelector('input[type=password]')`))) break;
  }
}
for (let i = 0; i < 4; i++) { if (!(await p.run(`return !!document.querySelector('.ph-viewer,.ph-player,.ph-sheet,.hz-editor')`))) break; key('KEYCODE_BACK'); await sleep(600); }
if (!(await p.invoke('phone_own')).folders.some((f) => f.path === D)) await p.invoke('phone_add', { paths: [D] });
// The very first folder: the welcome page goes with the next start.
if (await p.run(`return !!document.querySelector('.ph-setup')`)) { p.close?.(); stop(); await sleep(900); p = await open(); }
await look(p);
const id = await p.run(`const l=await window.__TAURI_INTERNALS__.invoke('library'); return l.rows.find(r=>r[5]==='edit-me.jpg'&&!r[11])?.[0]`);
ok('the picture is in the library', !!id, String(id));
const had = (await p.invoke('edit_older', { id })).length;
const where = (sel) => p.run(`const e=document.querySelector(${JSON.stringify(sel)}); if(!e) return null; const b=e.getBoundingClientRect(); return [b.x*devicePixelRatio,b.y*devicePixelRatio,b.width*devicePixelRatio,b.height*devicePixelRatio]`);
try {
  // To the pictures, then this one.
  if (await p.run(`return !!document.querySelector('.hm-door')`)) { await p.press('.hm-door:nth-child(2)'); await sleep(1800); }
  await p.until(`document.querySelector('.ph-cell')`);
  for (let i = 0; i < 40 && !(await p.run(`return !!document.querySelector('[data-file="${id}"]')`)); i++) { await p.run(`(document.querySelector('.ph-scroll,.ph-wall')||document.scrollingElement).scrollBy(0, innerHeight*0.8)`); await sleep(250); }
  await p.run(`document.querySelector('[data-file="${id}"]').scrollIntoView({block:'center'})`); await sleep(400);
  await p.press(`[data-file="${id}"]`); await p.until(`document.querySelector('.ph-viewer')`); await sleep(900);
  ok('the viewer has an Edit button', await p.run(`return !!document.querySelector('.ph-vbar [aria-label="Edit"]')`));
  await p.press('.ph-vbar [aria-label="Edit"]');
  await p.until(`document.querySelector('.hz-editor canvas.hz-editor-pic')?.width > 0`); await sleep(500);
  shot('e1-editor');
  // Where the sides of the screen are Hizou's, in Android's own words. Elsewhere a finger from the side goes back.
  const edges = () => [...adb('shell', 'dumpsys window | grep mSystemGestureExclusion=').matchAll(/\((\d+),(\d+),(\d+),(\d+)\)/g)].map((m) => m.slice(1).map(Number));
  for (const q of ['nw', 'ne', 'sw', 'se']) { const b = await where('.hz-crop-' + q), e = edges(); ok('a finger from the side gets the corner ' + q, e.some((r) => r[0] === 0 && r[2] >= b[0] + b[2] && r[1] <= b[1] && r[3] >= b[1] + b[3]), JSON.stringify({ b, e })); }
  await p.press('.hz-editor [aria-label="Turn right"]'); await sleep(300);
  await p.press('Square'); await sleep(400);
  // A real drag on a crop corner.
  const c = await where('.hz-crop-se');
  swipe(c[0] + c[2] / 2, c[1] + c[3] / 2, c[0] - 150, c[1] - 150, 400); await sleep(400);
  ok('dragging a corner makes the crop smaller', (await p.run(`return document.querySelector('.hz-crop-size').textContent`)) !== '800 × 800', await p.run(`return document.querySelector('.hz-crop-size').textContent`));
  shot('e2-crop');
  await p.press('Light and colour'); await sleep(400);
  ok('and goes back again without the crop', !edges().length, JSON.stringify(edges()));
  const s = await where('.hz-slider input');
  swipe(s[0] + s[2] / 2, s[1] + s[3] / 2, s[0] + s[2] * 0.8, s[1] + s[3] / 2, 400); await sleep(400);
  const v = await p.run(`return document.querySelector('.hz-slider-value').textContent`);
  ok('a finger moves the brightness', v.startsWith('+'), v);
  shot('e3-light');
  await p.press('Draw'); await sleep(400);
  const r = await where('.hz-editor-pic');
  swipe(r[0] + r[2] * 0.2, r[1] + r[3] * 0.3, r[0] + r[2] * 0.8, r[1] + r[3] * 0.7, 500); await sleep(400);
  ok('a finger draws', (await p.run(`return document.querySelectorAll('.hz-marks-svg [data-mark]').length`)) > 0);
  shot('e4-draw');
  await p.press('.hz-editor [aria-label="Eraser"]'); await sleep(300);
  ok('the eraser starts as a brush', (await p.run(`return document.querySelector('.hz-eraser [aria-checked=true]')?.textContent`)) === 'Brush');
  swipe(r[0] + r[2] * 0.5, r[1] + r[3] * 0.3, r[0] + r[2] * 0.5, r[1] + r[3] * 0.7, 400); await sleep(400);
  ok('a finger rubs part of it out', (await p.run(`return document.querySelectorAll('.hz-marks-svg [data-rub]').length`)) === 1);
  shot('e4b-rub');
  // Measured again: on a narrow phone the eraser's own settings make the picture smaller.
  const e = await where('.hz-editor-pic');
  // The screen's own size: phones differ.
  const png = readFileSync(OUT + 'e4b-rub.png'), pw = png.readUInt32BE(16), ph = png.readUInt32BE(20);
  const px = (x, y) => execFileSync('python', ['-I', PY, '--pixel', OUT + 'e4b-rub.png', x / pw, y / ph]).toString().trim().split(' ').map(Number);
  const isRed = (c) => c[0] > 180 && c[1] < 110 && c[2] < 110;
  const gap = px(e[0] + e[2] * 0.5, e[1] + e[3] * 0.5);
  // The line is thin: look a little above and below where it should cross.
  let line = [0, 0, 0]; for (let d = -30; d <= 30 && !isRed(line); d += 3) line = px(e[0] + e[2] * 0.3, e[1] + e[3] * (0.3 + 0.4 / 6) + d);
  ok('on screen, the rubbed spot shows the photo', !isRed(gap), String(gap));
  ok('on screen, the rest of the line stays', isRed(line), String(line));
  await p.press('.hz-editor-bar .gz-btn-primary');
  await p.until(`!document.querySelector('.hz-editor')`, 30000); await sleep(1500);
  const [w, h] = size().split('x').map(Number);
  ok('saved, turned and square', w === h && sum() !== was, `${w}x${h}`);
  ok('the old one is kept', (await p.invoke('edit_older', { id })).length === had + 1);
  ok('nothing else in the folder', adb('shell', `ls "${D}"`).trim() === 'edit-me.jpg', adb('shell', `ls -a "${D}"`));
  shot('e5-saved');

  // Earlier versions in the details, and bringing it back.
  await p.press('.ph-vbar [aria-label="Details"]'); await p.until(`document.querySelector('.hz-older img')`, 20000);
  await p.run(`document.querySelector('.hz-older').scrollIntoView({block:'center'})`); await sleep(500);
  shot('e6-earlier');
  await p.press('.hz-older .gz-btn'); await sleep(3000);
  ok('bringing it back puts the old one in place', sum() === was);
  for (let i = 0; i < 3 && (await p.run(`return !!document.querySelector('.ph-sheet')`)); i++) { key('KEYCODE_BACK'); await sleep(700); }

  // Back with changes asks first; back again keeps editing.
  await p.press('.ph-vbar [aria-label="Edit"]');
  await p.until(`document.querySelector('.hz-editor canvas.hz-editor-pic')?.width > 0`); await sleep(400);
  await p.press('.hz-editor [aria-label="Turn left"]'); await sleep(300);
  key('KEYCODE_BACK'); await sleep(500);
  ok('the back button asks first', await p.run(`return !!document.querySelector('.hz-editor [role=dialog]')`));
  shot('e7-leave');
  key('KEYCODE_BACK'); await sleep(500);
  ok('back again keeps editing', await p.run(`return !!document.querySelector('.hz-editor') && !document.querySelector('.hz-editor [role=dialog]')`));
  key('KEYCODE_BACK'); await sleep(500);
  await p.press('Leave'); await sleep(600);
  ok('leave closes it, the viewer stays', await p.run(`return !document.querySelector('.hz-editor') && !!document.querySelector('.ph-viewer')`));
  ok('nothing saved', sum() === was && (await p.invoke('edit_older', { id })).length === had + 1);
} catch (e) { ok('ran through', false, e.message); try { if (front()) shot('e-failed'); } catch {} }
console.log('errors', p.errors.filter((e) => !/^(info|verbose)/.test(e)).slice(0, 6));
p.close(); end();
