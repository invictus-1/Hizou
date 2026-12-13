// Going from one video to the next on the phone, and who gets the sides of the screen while cutting. Run as
//   node tests/next-phone.mjs <folder with the phone helpers pd.mjs and own2.mjs>
// Needs ffmpeg on the PC. With made-up videos and real touches, in "Hizou test" only.
import { execFileSync } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
const at = (f) => import(pathToFileURL(join(process.argv[2], f)));
const { ready, open: first, look, ok, end, T, sleep, adb } = await at('own2.mjs');
const { raw, swipe, key } = await at('pd.mjs');
const open = async () => { let p = await first(); if (await p.run(`return !!document.querySelector('.wl')`)) { await p.run('setTimeout(()=>location.reload(),50)'); await sleep(2500); p.close(); p = await first(); } return p; };
const D = `${T}/Next ${Date.now()}`, pc = join(tmpdir(), 'hizou-next-phone'); mkdirSync(pc, { recursive: true });
// Lengths of their own, so that it's clear which one is on. Another sound each time: Hizou knows a file again by
// what's in it, with the place where it was left.
const hz = 300 + (Date.now() % 5000);
const clip = (name, d, f0) => { const f = join(pc, name); execFileSync('ffmpeg', ['-v', 'error', '-y', '-f', 'lavfi', '-i', `testsrc2=s=1280x720:r=30:d=${d}`, '-f', 'lavfi', '-i', `sine=f=${f0}:r=48000:d=${d}`, '-c:v', 'libx264', '-preset', 'veryfast', '-pix_fmt', 'yuv420p', '-g', '30', '-c:a', 'aac', f]); raw('push', f, `${D}/${name}`); };
await ready(); console.log('the phone is ready');
adb('shell', `mkdir -p "${D}"`);
clip('one.mp4', 60, hz); clip('two.mp4', 61, hz + 7); clip('three.mp4', 62, hz + 13);
let p = await open();
const rows = async () => (await p.invoke('library')).rows, live = async (n) => (await rows()).find((r) => r[5] === n && !r[11] && Math.abs(r[14] - { one: 60, two: 61, three: 62 }[n.slice(0, -4)]) < 0.6);
for (let i = 0; i < 5 && (await p.run(`return !!document.querySelector('.ph-viewer,.ph-player,.ph-sheet,.hz-cutter')`)); i++) { key('KEYCODE_BACK'); await sleep(700); }
for (const f of (await p.invoke('phone_own')).folders.filter((f) => f.path.startsWith(T + '/Next'))) await p.invoke('phone_remove', { id: f.id });
if (!(await p.invoke('phone_own')).folders.some((f) => D.startsWith(f.path + '/'))) await p.invoke('phone_add', { paths: [D] });
await look(p); p.close(); p = await open(); await look(p);
/** What the engine itself says, heard as the page hears it. */
const hear = `if(!window.__t){window.__t=[];const T=window.__TAURI_INTERNALS__;await T.invoke('plugin:event|listen',{event:'player-time',target:{kind:'Any'},handler:T.transformCallback((e)=>window.__t.push([Date.now(),e.payload.pos,e.payload.dur,document.querySelector('.ph-time span')?.textContent]))})}`;
const time = () => p.run('return window.__t.at(-1)');
const size = JSON.parse(await p.run('return JSON.stringify([innerWidth*devicePixelRatio,innerHeight*devicePixelRatio])'));
/** A finger, sideways over the video: the next one, or the one before. */
const go = async (by) => { const [w, h] = JSON.parse(await p.run('return JSON.stringify([innerWidth*devicePixelRatio,innerHeight*devicePixelRatio])')); swipe(w * (by > 0 ? 0.8 : 0.2), h * 0.35, w * (by > 0 ? 0.2 : 0.8), h * 0.35, 160); };
try {
  await p.run(hear);
  if (!(await p.run(`return !!document.querySelector('.ph-cell')`))) { if (await p.run(`return !!document.querySelector('.hm-door')`)) await p.press('.hm-door:nth-child(1)'); await sleep(1800); }
  const id = (await live('one.mp4'))[0];
  for (let i = 0; i < 60 && !(await p.run(`return !!document.querySelector('[data-file="${id}"]')`)); i++) { await p.run(`(document.querySelector('.ph-scroll,.ph-wall')||document.scrollingElement).scrollBy(0, innerHeight*0.8)`); await sleep(250); }
  await p.press(`[data-file="${id}"]`); await p.until(`document.querySelector('.ph-player')`); await sleep(21500);
  const a = await time(); ok('the first one plays', Math.abs(a[2] - 60) < 0.5 && a[1] > 15, a);
  // The order on the wall may be either way.
  const dir = (await p.run(`const e=document.querySelector('.ph-vbar em'); return Number(e.textContent.split(' / ')[0].replace(/\\D/g,''))`)) > 2 ? -1 : 1;
  await p.run('window.__t=[]'); await go(dir); await sleep(3500);
  const b = await time(), all = await p.run('return window.__t'); ok('another one is on', Math.abs(b[2] - a[2]) > 0.5, b);
  ok('it begins at the beginning', b[1] < 4.5, `${b[1]} s after 3.5 s; the one before was at ${a[1]}`);
  ok('nor was the place of the last one shown', all.filter((x) => Math.abs(x[2] - b[2]) < 0.5).every((x) => x[1] < 5), JSON.stringify(all));
  await sleep(18000);
  const n = (await rows()).filter((r) => [id].includes(r[0]) || Math.abs(r[14] - b[2]) < 0.3 && ['one.mp4', 'two.mp4', 'three.mp4'].includes(r[5]) && !r[11]);
  ok('both count as played', n.length >= 2 && n.every((r) => r[15] === 1), JSON.stringify(n.map((r) => [r[5], r[15]])));
  await go(-dir); await sleep(2500);
  const c = await time(); ok('the first one goes on where it was left', Math.abs(c[2] - 60) < 0.5 && c[1] > a[1] - 1 && c[1] < a[1] + 6, c);
  // Quickly past the others: none of them may take over a place that isn't its own.
  await go(dir); await sleep(420); await go(dir); await sleep(420); await go(-dir); await sleep(420); await go(-dir); await sleep(1500);
  key('KEYCODE_BACK'); await sleep(1200);
  const passed = (await rows()).filter((r) => ['two.mp4', 'three.mp4'].includes(r[5]) && !r[11] && Math.abs(r[14] - b[2]) > 0.3).map((r) => r[19]);
  ok('one that was only passed has no place to go on from', passed.every((x) => x < 5), JSON.stringify(passed));
  ok('no errors in the page', !p.errors.filter((e) => /Error/.test(e) && !/ERR_|Failed to load/.test(e)).length, p.errors.slice(0, 3).join(' | '));
} catch (e) { ok('it got to the end', false, e.stack); }
end();
