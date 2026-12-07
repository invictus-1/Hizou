// Clicking, comparing, copying, moving and deleting, on copies of a few pictures:
// node tests/files.mjs <folder with a few pictures> <empty work folder>. Leaves one picture in the Recycle Bin.
import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { launch, sleep } from './drive.mjs';
const [from, work] = process.argv.slice(2).map((p) => resolve(p));
const data = work + '/data', pics = resolve(work, 'pics');
mkdirSync(data, { recursive: true }); mkdirSync(resolve(pics, 'Sorted'), { recursive: true });
for (const f of readdirSync(from).filter((f) => /\.(jpe?g|png)$/i.test(f)).slice(0, 14)) cpSync(resolve(from, f), resolve(pics, f));
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const h = await launch(data);
const has = (sel) => h.run(`return !!document.querySelector(${JSON.stringify(sel)})`);
const text = (sel) => h.run(`return document.querySelector(${JSON.stringify(sel)})?.textContent ?? ''`);
const spot = async (n) => JSON.parse(await h.run(`const c=[...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name').textContent===${JSON.stringify(n)}).querySelector('.hz-pic').getBoundingClientRect(); return JSON.stringify([c.x+c.width/2,c.y+c.height/2])`));
const press = async ([x, y], clickCount = 1, modifiers = 0) => { for (const type of ['mousePressed', 'mouseReleased']) await h.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons: 1, clickCount, modifiers }); };
const button = (t, within = 'body') => h.run(`const b=[...document.querySelectorAll(${JSON.stringify(within + ' button')})].find(b=>b.textContent.trim()===${JSON.stringify(t)}||b.title===${JSON.stringify(t)}); if(!b) throw new Error('no button '+${JSON.stringify(t)}); b.click()`);
try {
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.run(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"images"}'); localStorage.setItem('hizou.sort','{"by":"name","desc":false,"seed":1}')`);
  await h.invoke('add_root', { path: pics });
  await h.run(`setTimeout(() => window.__TAURI_INTERNALS__.invoke('remap'), 50)`);
  await h.until(`document.querySelectorAll('.hz-card').length >= 5 && !document.querySelector('.hz-job')`, 60000); await sleep(1200);
  const names = await h.run(`return [...document.querySelectorAll('.hz-card')].sort((a,b)=>a.dataset.i-b.dataset.i).map(c=>c.querySelector('.hz-name').textContent)`);

  const at = await spot(names[7]);
  await press(at); await sleep(700);
  check('a click shows details', (await has('.hz-details')) && !(await has('.hz-viewer')), await h.run(`return document.querySelector('.hz-title').placeholder`));
  check('and keeps the picture in view', await h.run(`return !!document.querySelector('.hz-focus')`));
  await h.run(`document.querySelector('.hz-details-head button').click()`); await sleep(600);
  const two = await spot(names[5]);
  await press(two); await sleep(120); await press(two, 2); await sleep(500);
  check('a double-click opens the same one', (await text('.hz-viewer-name')) === names[5], await text('.hz-viewer-name'));
  await h.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 900, y: 600, deltaX: 0, deltaY: -600, modifiers: 2 }); await sleep(200);
  check('Ctrl+wheel zooms', /scale\((?!1\))/.test(await h.run(`return document.querySelector('.hz-page img').style.transform`)), await h.run(`return document.querySelector('.hz-page img').style.transform`));
  await h.key('Escape', 'Escape', 27); await sleep(300);

  // Compare
  for (const n of names.slice(0, 2)) await press(await spot(n), 1, 2);
  await sleep(300); await h.shot(work + '/1-selected.png');
  await button('Compare'); await sleep(900);
  await h.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 500, y: 500, deltaX: 0, deltaY: -400 }); await sleep(300);
  const zooms = await h.run(`return [...document.querySelectorAll('.hz-cmp img')].map(i=>i.style.transform)`);
  check('compare zooms both together', zooms.length === 2 && zooms[0] === zooms[1] && !/scale\(1\)/.test(zooms[0]), zooms[0]);
  await h.shot(work + '/2-compare.png');
  await h.key('0', 'Digit0', 48); await h.key('s', 'KeyS', 83); await sleep(300);
  check('slider', await has('.hz-cmp-bar')); await h.shot(work + '/3-slider.png');
  await h.key('Escape', 'Escape', 27); await sleep(300);

  // Copy: what Explorer would paste
  await h.key('c', 'KeyC', 67, 2); await sleep(700);
  const pasted = execFileSync('powershell', ['-NoProfile', '-STA', '-Command', 'Add-Type -A System.Windows.Forms; [Windows.Forms.Clipboard]::GetFileDropList()']).toString().trim().split(/\r?\n/);
  check('Ctrl+C copies the files', pasted.length === 2 && pasted.every((p) => p.startsWith(pics)), pasted.length);
  const rows = (await h.invoke('library')).rows;
  await h.invoke('copy_picture', { file: rows[0][0] });
  check('copy as a picture', execFileSync('powershell', ['-NoProfile', '-STA', '-Command', 'Add-Type -A System.Windows.Forms; $i=[Windows.Forms.Clipboard]::GetImage(); "$($i.Width)x$($i.Height)"']).toString().trim() === `${rows[0][12]}x${rows[0][13]}`);

  // Move the two, then delete one
  await button('Move to another folder'); await sleep(400);
  check('typing finds no folder that has nothing in it yet', await has('.hz-move')); await h.shot(work + '/4-move.png');
  await button('Cancel'); await sleep(200);
  const ids = rows.filter((r) => names.slice(0, 2).includes(r[5].replace(/\.[^.]+$/, ''))).map((r) => r[0]);
  await h.invoke('move_files', { files: ids, to: resolve(pics, 'Sorted') });
  check('moved on disk', readdirSync(resolve(pics, 'Sorted')).length === 2);
  check('and in the library', (await h.invoke('library')).rows.length === rows.length && (await h.invoke('scan')).added === 0);
  await h.run(`setTimeout(() => window.__TAURI_INTERNALS__.invoke('remap'), 50)`); await sleep(1800);
  await h.run(`document.querySelector('.hz-scroll').click()`);
  const last = names[names.length - 1];
  await press(await spot(last)); await sleep(500); await h.key('Delete', 'Delete', 46); await sleep(300);
  check('Delete asks first', (await text('.hz-scrim')).includes('Recycle Bin')); await h.shot(work + '/5-delete.png');
  await button('Delete', '.hz-scrim'); await sleep(2500);
  check('then it is gone', !readdirSync(pics).some((f) => f.startsWith(last + '.')) && !(await h.run(`return [...document.querySelectorAll('.hz-name')].some(n=>n.textContent===${JSON.stringify(last)})`)), await text('.hz-toast'));
  await h.run(`localStorage.setItem('hizou.clicks','{"image":"open","video":"open"}'); setTimeout(() => window.__TAURI_INTERNALS__.invoke('remap'), 50)`); await sleep(1800);
  await press(await spot(names[4])); await sleep(400);
  check('one click opens it if you choose that', await has('.hz-viewer'));
  check('no errors', !h.errors.length, h.errors.slice(0, 3).join(' | '));
} catch (e) { fails++; console.log('FAIL', e.message); await h.shot(work + '/failed.png').catch(() => {}); }
await h.close();
console.log(fails ? `${fails} failed` : 'All good');
process.exit(fails ? 1 : 0);
