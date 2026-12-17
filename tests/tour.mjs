// Walks through the app on a demo library: node tests/tour.mjs <demo library folder> <work folder>
import { execFileSync } from 'node:child_process';
import { mkdirSync, rmSync } from 'node:fs';
import { launch, sleep, soon } from './drive.mjs';

const [lib, work] = process.argv.slice(2);
const data = work + '/tour-data', only = process.argv[4] === 'library'; // (only makes the library for the other scripts)
rmSync(data, { recursive: true, force: true });
mkdirSync(data, { recursive: true });
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };

const h = await launch(data);
try {
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.calm();
  await h.shot(work + '/1-welcome.png');
  await h.invoke('add_root', { path: lib.replaceAll('/', '\\') });
  await h.remap();
  await h.until(`document.querySelectorAll('.hz-card').length >= 5`);
  await h.until(`!document.querySelector('.hz-job') && document.querySelectorAll('.hz-card img').length >= 5`, 240000);
  await h.calm();
  if (!only) {
  await h.shot(work + '/2-videos.png');
  const names = () => h.run(`return [...document.querySelectorAll('.hz-card')].sort((a,b)=>a.dataset.i-b.dataset.i).map(c=>c.querySelector('.hz-name').textContent)`);
  /** The names, once they're these. (Otherwise what they are after a while.) */
  const shows = async (want) => { await soon(async () => (await names()).join() === want, 10000); return (await names()).join(); };
  const click = (text) => h.run(`const b=[...document.querySelectorAll('.hz-side button')].find(b=>b.querySelector('span')?.textContent===${JSON.stringify(text)}); b.click()`);
  const sortBy = (v) => h.run(`const s=document.querySelector('.hz-pick select'); Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype,'value').set.call(s,${JSON.stringify(v)}); s.dispatchEvent(new Event('change',{bubbles:true}))`);

  await click('Folders'); await h.calm();
  await h.until(`document.querySelectorAll('.hz-card').length === 1`);
  await h.run(`document.querySelector('.hz-card').click()`); await h.until(`document.querySelectorAll('.hz-card').length === 3`); await h.calm();
  await sortBy('name'); let n = await shows('Clips,Sketchbook,Travel');
  check('folders first, by name', n === 'Clips,Sketchbook,Travel', n);
  await h.shot(work + '/3-folders.png');
  await sortBy('modified'); await h.calm();
  check('folders by date modified', (await names()).length === 3, (await names()).join());
  await sortBy('name'); await h.calm();
  // (Two clicks at one place within half a second are a double-click, which is about the first one's card.)
  await sleep(500); await h.run(`[...document.querySelectorAll('.hz-card')].find(c=>c.textContent.includes('Travel')).click()`); await shows('Coast'); await h.calm();
  await sleep(500); await h.run(`[...document.querySelectorAll('.hz-card')].find(c=>c.textContent.includes('Coast')).click()`); n = await shows('Coast drive 1,Coast drive 2,Coast drive 10'); await h.calm();
  check('names sort like numbers', n === 'Coast drive 1,Coast drive 2,Coast drive 10', n);
  await h.run(`document.querySelector('.hz-more').click()`); await h.calm();
  await h.shot(work + '/4-details.png');

  // Pictures really load
  const broken = await h.run(`return [...document.images].filter(i=>i.complete&&!i.naturalWidth).length`);
  check('no broken pictures', broken === 0, broken);

  // Play for real: 35 s clip counts after 30% (10.5 s)
  await sleep(500); await h.run(`document.querySelector('.hz-card').click()`); await h.calm();
  check('one click on a video shows its details', await h.run(`return !!document.querySelector('.hz-details')`));
  await sleep(500); await h.run(`const c=document.querySelector('.hz-card'); c.click(); c.click()`);
  await h.plays('Coast drive 1.mp4');
  // By the video's own clock: on a busy PC it may begin late.
  const at = async (s) => { if (!(await soon(async () => (await h.mpv('get_property', 'time-pos')) >= s, 60000))) throw new Error(`The video didn't get to ${s} s`); };
  const drive = () => h.run(`const l=await window.__TAURI_INTERNALS__.invoke('library'); return l.rows.find(r=>r[5]==='Coast drive 1.mp4')`);
  await at(4);
  let d = await drive();
  const early = await h.mpv('get_property', 'time-pos');
  check('not counted after 4 seconds', d[15] === 0 && early < 10.5, `at ${early}`);
  await at(12.5);
  d = await soon(async () => { const r = await drive(); return r[15] && r; }, 3000) || await drive();
  check('one play after 12 seconds', d[15] === 1, `plays ${d[15]}`);
  check('resume point saved', d[19] > 5 && d[19] < 14, d[19]);
  check('watched time saved', d[20] > 5 && d[20] < 14, d[20]);
  console.log('player-open', h.app.pid);
  execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', 'tests/window-shot.ps1', '-ProcessId', String(h.app.pid), '-Out', work + '/5-player.png']);

  await h.invoke('hide'); await soon(async () => !(await h.mpv('get_property', 'path')), 5000);

  }
  // Private folders
  await h.invoke('set_pin', { old: '', new: '2468' });
  const root = (await h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).roots[0]`));
  await h.invoke('set_root', { ...root, private: true });
  await h.invoke('lock');
  const locked = await h.run(`const l=await window.__TAURI_INTERNALS__.invoke('library'); return [l.rows.length,l.folders.length,l.roots.length]`);
  check('locked hides everything private', locked.join() === '0,0,0', locked.join());
  check('wrong PIN refused', await h.invoke('unlock', { pin: '1111' }).then(() => false, () => true));
  await h.invoke('unlock', { pin: '2468' });
  check('right PIN opens', (await h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).rows.length`)) > 15);
  check('no errors in the page', h.errors.length === 0, h.errors.slice(0, 5).join(' | '));
} catch (e) { fails++; console.log('FAIL', e.message, h.errors.join(' | ')); await h.shot(work + '/fail.png'); }
await h.close();
console.log(fails ? `${fails} failed` : 'all good');
process.exit(fails ? 1 : 0);
