// Checks the built-in player's mouse and keys, on the library tests/tour.mjs left: node tests/player.mjs <work folder>
import { execFileSync } from 'node:child_process';
import { launch, sleep, soon } from './drive.mjs';

const work = process.argv[2];
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const h = await launch(work + '/tour-data');
const ps = (file, ...a) => execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', `tests/${file}`, '-ProcessId', String(h.app.pid), ...a]).toString().trim().split(/\r?\n/);
const input = (what) => ps('player-input.ps1', '-Do', what);
const row = () => h.run(`const l=await window.__TAURI_INTERNALS__.invoke('library'); return l.rows.find(r=>r[5]==='Coast drive 2.mp4')`);
try {
  await h.invoke('unlock', { pin: '2468' }).catch(() => {});
  const id = (await row())[0];
  await h.run(`const l=await window.__TAURI_INTERNALS__.invoke('library'); window.ids=l.rows.filter(r=>/^Coast drive/.test(r[5])).map(r=>r[0])`);
  const play = () => h.run(`await window.__TAURI_INTERNALS__.invoke('play',{queue:ids,at:ids.indexOf(${id}),from:0})`);
  await h.calm(); await play(); await h.plays('Coast drive 2.mp4'); await soon(() => input('visible')[0] === 'True'); await sleep(1500);
  const [enabled, size, focus] = input('enabled; size; focus');
  // Posted messages get through to a switched-off window; a real mouse and keyboard don't.
  check('the player takes real input', enabled === 'True', enabled);
  check('the player has the keyboard', focus === 'mpv' || !focus, focus || '(not checked: Hizou is behind another window)');
  const [w, ht] = size.split(' ').map(Number);
  const before = await row();
  input(`key 0x4F; wait 300; key 0x4F`);
  const after = await soon(async () => { const r = await row(); return r.some((v, i) => v - before[i] === 2) && r; }, 10000) || await row();
  const changed = after.map((v, i) => (v !== before[i] ? i : -1)).filter((i) => i >= 0);
  check('O key counts twice', changed.some((i) => after[i] - before[i] === 2), changed.join());
  input(`key 0x35; wait 300; click ${w >> 1} ${ht >> 1}; wait 700; move ${w >> 1} ${ht >> 1}`);
  await soon(() => h.mpv('get_property', 'pause'));
  ps('window-shot.ps1', '-Out', work + '/6-controls.png');
  await sleep(2500); // (the controls go away by themselves)
  ps('window-shot.ps1', '-Out', work + '/7-paused.png');
  check('still open', input('visible')[0] === 'True', input('enabled; focus').join());
  input('key 0x1B');
  check('Esc closes it', await soon(() => input('visible')[0] === 'False'));
  await h.calm();
  check('the interface has the keyboard back', input('focus')[0] !== 'mpv');
  const left = (await h.mpv('get_property', 'input-bindings')).filter((b) => / main hz-/.test(b.cmd)).map((b) => b.key).sort().join();
  check('Esc and F9 would work without player.lua too', left === 'ESC,F9', left);
  const resume = (await row())[19];
  check('5 key jumped to half way, and the click paused there', resume > 16 && resume < 20.5, resume);
  await play(); await h.plays('Coast drive 2.mp4'); input('key 0x78');
  check('F9 hides it', await soon(async () => await h.invoke('plugin:window|is_minimized', { label: 'main' }).catch((e) => String(e)) === true || input('visible')[0] === 'False'));
  await h.calm();
  check('F9 locks', (await h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).rows.length`)) === 0);
  // From fullscreen too: it goes, stays gone, and isn't fullscreen any more once it's back.
  const small = () => h.invoke('plugin:window|is_minimized', { label: 'main' }), full = () => h.invoke('plugin:window|is_fullscreen', { label: 'main' });
  const back = async () => { ps('player-input.ps1', '-Do', 'restore'); return soon(async () => !(await small())); };
  await back(); await h.invoke('unlock', { pin: '2468' }); await h.calm();
  await play(); await h.plays('Coast drive 2.mp4'); input('key 0x46');
  check('F makes it fullscreen', await soon(full));
  input('key 0x78'); await soon(small); await sleep(2000);
  check('F9 hides a fullscreen video, and nothing brings it back', await small());
  check('and it comes back in its window', await back() && await soon(async () => !(await full())));
  check('no errors in the page', h.errors.length === 0, h.errors.join(' | '));
} catch (e) { fails++; console.log('FAIL', e.message); }
await h.close();
process.exit(fails ? 1 : 0);
