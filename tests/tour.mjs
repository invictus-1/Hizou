// Walks through the app on a demo library: node tests/tour.mjs <demo library folder> <work folder>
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
  const some = only ? 3 : 5; // (the other scripts may get a library with fewer videos)
  await h.until(`document.querySelectorAll('.hz-card').length >= ${some}`);
  console.log('     the library is there');
  await h.until(`!document.querySelector('.hz-job') && document.querySelectorAll('.hz-card img').length >= ${some}`, 240000);
  console.log('     covers and previews are made');
  await h.calm();
  if (!only) {
  await h.shot(work + '/2-videos.png');
  const names = () => h.run(`return [...document.querySelectorAll('.hz-card')].sort((a,b)=>a.dataset.i-b.dataset.i).map(c=>c.querySelector('.hz-name').textContent)`);
  /** The names, once they're these. (Otherwise what they are after a while.) */
  const shows = async (want) => { await soon(async () => (await names()).join() === want, 10000); return (await names()).join(); };
  const click = (text) => h.run(`const b=[...document.querySelectorAll('.hz-side button')].find(b=>b.querySelector('span')?.textContent===${JSON.stringify(text)}); b.click()`);
  const sortBy = (v) => h.run(`const s=document.querySelector('.hz-pick select'); Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype,'value').set.call(s,${JSON.stringify(v)}); s.dispatchEvent(new Event('change',{bubbles:true}))`);

  // (The start page lies on top until it's left.)
  await h.key('Escape', 'Escape', 27); check('Escape leaves the start page', await soon(() => h.run(`return !document.querySelector('.hm-doors')`), 8000)); await h.calm();
  await click('Folders'); await h.calm();
  await h.until(`document.querySelectorAll('.hz-card').length === 1`);
  await h.run(`document.querySelector('.hz-card').click()`); await h.until(`document.querySelectorAll('.hz-card').length > 3`); await h.calm();
  // A folder shows what's in its subfolders too, unless they're left out
  const counted = (want) => soon(() => h.run(`return document.querySelector('.hz-n').textContent === ${JSON.stringify(want)}`), 8000), says = () => h.run(`return document.querySelector('.hz-n').textContent`);
  const press = (text) => h.run(`[...document.querySelectorAll('.hz-main button')].find(b=>b.textContent===${JSON.stringify(text)}).click()`), tick = (text) => h.run(`[...document.querySelectorAll('label.hz-check')].find(l=>l.textContent===${JSON.stringify(text)}).querySelector('input').click()`);
  check('a folder shows the files of its subfolders', await counted('3 folders, 25 files'), await says());
  await sortBy('name'); check('with the folders before them', (await soon(async () => (await names()).slice(0, 3).join() === 'Clips,Sketchbook,Travel', 8000)), (await names()).slice(0, 5).join());
  await press('Leave some out'); await h.calm(); await h.shot(work + '/3-subfolders.png');
  await tick('Sketchbook'); check('one that is left out does not show', await counted('3 folders, 7 files'), await says());
  await tick('Travel'); check('nor one with folders of its own, and those with it', await counted('3 folders, 4 files') && await h.run(`const c=[...document.querySelectorAll('.hz-subs label')].find(l=>l.textContent==='Coast').querySelector('input'); return c.disabled && !c.checked`), await says());
  await h.key('Escape', 'Escape', 27); await h.calm();
  check('Escape closes the ticks, and the folder stays', await h.run(`return !document.querySelector('.hz-subs') && document.querySelectorAll('.hz-card').length === 7`));
  check('the button says how many', await h.run(`return [...document.querySelectorAll('.hz-main button')].some(b=>b.textContent==='Left out: 2')`));
  await h.run(`[...document.querySelectorAll('.hz-card')].find(c=>c.textContent.includes('Sketchbook')).click()`); check('opened itself, it shows', await counted('18 files'), await says());
  await sleep(500); await h.run(`document.querySelector('.hz-bar .gz-iconbtn').click()`); await counted('3 folders, 4 files');
  await press('Left out: 2'); await press('None'); check('none of them', await counted('3 folders'), await says()); await press('All'); check('all of them', await counted('3 folders, 25 files'), await says());
  await h.key('Escape', 'Escape', 27); await h.calm();
  await tick('Include subfolders');
  let n = await shows('Clips,Sketchbook,Travel');
  check('folders first, by name', n === 'Clips,Sketchbook,Travel', n);
  await h.shot(work + '/3-folders.png');
  await sortBy('modified'); await h.calm();
  check('folders by date modified', (await names()).length === 3, (await names()).join());
  await sortBy('name'); await h.calm();
  // (Two clicks at one place within half a second are a double-click, which is about the first one's card.)
  await sleep(500); await h.run(`[...document.querySelectorAll('.hz-card')].find(c=>c.textContent.includes('Travel')).click()`); await shows('Coast'); await h.calm(); await tick('Include subfolders'); check('and one folder deeper too', (await soon(async () => (await names()).length === 4, 8000)), (await names()).join());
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
  // Saved again and again while it plays: on a busy PC it's further on by now.
  const now = await h.mpv('get_property', 'time-pos');
  check('watched time saved', d[20] > 5 && d[20] < now + 1, `${d[20]} at ${now}`);
  console.log('player-open', h.app.pid);
  await h.photo(work + '/5-player.png');

  await h.invoke('hide'); await soon(async () => !(await h.mpv('get_property', 'path')), 5000);

  // The wall with films, without the hall in front. (browser-tabs.mjs looks at it with real keys, on a PC that can't make films.)
  await h.reload(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"videos"}')`);
  await h.until(`document.querySelectorAll('.hz-card').length >= 5`); await h.calm();
  const films = () => h.run(`return [...document.querySelectorAll('.hz-live')].map(v=>v.tagName==='VIDEO'?[v.paused,v.currentTime,v.classList.contains('on')]:null)`);
  const cards = await h.run(`return [...document.querySelectorAll('.hz-card')].filter(c=>{const r=c.getBoundingClientRect(); return r.top<innerHeight&&r.bottom>0&&c.querySelector('.hz-badge')}).length`);
  const each = async (what) => { const f = await films(); return f.length >= Math.max(3, cards) && f.every((v) => v && what(v)); };
  check('no wall unless asked', (await films()).length === 0);
  await h.key('w', 'KeyW', 87);
  check('the wall: every video in sight plays, as a film', await soon(() => each((v) => !v[0] && v[1] > 0.2 && v[2]), 15000), `${cards} cards, ${JSON.stringify(await films())}`);
  await h.shot(work + '/6-wall.png');
  const other = await h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).rows.find(r=>r[5]==='Coast drive 2.mp4')[0]`);
  await h.invoke('play', { queue: [other], at: 0, from: 0, place: 'front' }); await h.plays('Coast drive 2.mp4');
  check('it rests behind a video', await soon(() => each((v) => v[0])));
  await h.invoke('tab_close', { id: null });
  check('and goes on after it', await soon(() => each((v) => !v[0])));
  await h.key('w', 'KeyW', 87); check('W ends it', await soon(async () => (await films()).length === 0)); await h.calm();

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
