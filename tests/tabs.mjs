// Checks tabs and autoplay, on the library tests/tour.mjs left: node tests/tabs.mjs <work folder> [play | wait]
import { launch, sleep, soon } from './drive.mjs';

const work = process.argv[2], only = process.argv[3], part = (p) => !only || only === p;
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const h = await launch(work + '/tour-data');
const input = h.input;
const mpv = h.mpv, where = () => mpv('get_property', 'time-pos');
const key = (k) => mpv('keypress', k), move = (x, y) => mpv('mouse', x, y);
const shot = (name) => h.photo(`${work}/${name}.png`);
const rows = () => h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).rows`);
const tabs = async () => { const all = await rows(), t = await h.invoke('tabs_open'); return { n: t.length, names: t.map((x) => all.find((r) => r[0] === x.file)?.[5].replace('.mp4', '')).join(), on: all.find((r) => r[0] === t.find((x) => x.on)?.file)?.[5].replace('.mp4', '') }; };
const strip = () => h.run(`return [...document.querySelectorAll('.hz-tab')].map(t=>t.textContent).join()`);
const press = (name, button) => h.run(`const c=[...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name').textContent===${JSON.stringify(name)}); c.scrollIntoView({block:'center'}); const r=c.getBoundingClientRect(); return [r.x+r.width/2,r.y+40]`)
  .then(async ([x, y]) => { for (const type of ['mousePressed', 'mouseReleased']) await h.send('Input.dispatchMouseEvent', { type, x, y, button, clickCount: 1 }); });
const visible = async () => (await input('visible'))[0] === 'True', hidden = async () => !(await visible());
try {
  await h.until('window.__TAURI_INTERNALS__');
  await h.invoke('unlock', { pin: '2468' });
  await h.reload(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"videos"}'); localStorage.setItem('hizou.sort','{"by":"name","desc":false,"seed":1}')`);
  await h.until(`document.querySelectorAll('.hz-card').length >= 3`);
  await h.calm();

  const on = async (name) => (await tabs()).on === name, goes = (name, ms = 20000) => soon(() => on(name), ms);
  const plays = async (n) => (await rows()).find((r) => r[5] === n)[15], many = (n) => soon(async () => (await tabs()).n === n);
  // The first part is about tabs that play as soon as they're gone to.
  await h.invoke('set_tabs_wait', { on: false });

  if (part('play')) {
  // Clicking a few, one after the other, without leaving the library
  for (const n of ['Coast drive 1', 'Coast drive 2', 'Coast drive 10']) { await press(n, 'middle'); await h.calm(); }
  await h.calm();
  check('middle-click puts each in its own tab', (await strip()) === 'Coast drive 1,Coast drive 2,Coast drive 10', await strip());
  check('and the library stays in front', await hidden());
  await press('Coast drive 2', 'middle'); await h.calm();
  check('the same video again makes no second tab', (await tabs()).n === 3);
  await h.shot(work + '/t1-library.png');

  await h.run(`document.querySelector('.hz-tab-main').click()`);
  check('a tab opens the player', await soon(visible)); await h.plays('Coast drive 1.mp4');
  const [w, ht] = (await input('size'))[0].split(' ').map(Number);
  const dpi = await h.run('return devicePixelRatio');
  const tabX = (i) => Math.round((120 + 230 * i + 60) * dpi), tabY = Math.round(18 * dpi);
  await move(w >> 1, 200); await move(tabX(1), tabY); await sleep(300); await shot('t2-player');
  await key('5'); await soon(async () => (await where()) > 17, 5000); await sleep(1500); const put = await where(); // (Hizou notes the place a few times a second)
  await move(tabX(1), tabY + 2); await move(tabX(1), tabY); await sleep(80); await mpv('keydown', 'MBTN_LEFT'); await mpv('keyup', 'MBTN_LEFT');
  check('clicking a tab in the player goes to it', await goes('Coast drive 2'), (await tabs()).on); await h.plays('Coast drive 2.mp4');
  await key('Ctrl+Shift+TAB');
  check('Ctrl+Shift+Tab goes back', await goes('Coast drive 1'), (await tabs()).on); const back = await h.plays('Coast drive 1.mp4'), then = await where();
  await key('ESC');
  check('Esc goes back to the library and keeps the tabs', await soon(hidden) && (await strip()).split(',').length === 3); await h.calm();
  const left = (await rows()).find((r) => r[5] === 'Coast drive 1.mp4')[19];
  check('a tab keeps its place', put > 10.5 && put < 20 && back > put - 0.5 && back < put + 8 && left > 10.5 && left >= then - 0.5 && left < then + 4, `${put} ${back} ${then} ${left}`);
  await h.key('Tab', 'Tab', 9, 2);
  check('Ctrl+Tab in the library goes back to the last one', await soon(visible) && (await tabs()).on === 'Coast drive 1'); await h.plays('Coast drive 1.mp4');

  // One viewing is one play, however often you come and go
  const before = await plays('Coast drive 10.mp4');
  await key('Ctrl+Shift+TAB');
  check('tabs go round', await goes('Coast drive 10'), (await tabs()).on); await h.plays('Coast drive 10.mp4');
  await key('0');
  const once = await soon(async () => ((await plays('Coast drive 10.mp4')) > before && (await where()) > 11.5 ? plays('Coast drive 10.mp4') : 0), 60000) || await plays('Coast drive 10.mp4');
  for (const n of ['Coast drive 1', 'Coast drive 2', 'Coast drive 10']) { await key('Ctrl+TAB'); await goes(n); await h.plays(n + '.mp4'); }
  // To its end, more than long enough to count again.
  await soon(() => mpv('get_property', 'eof-reached'), 60000); const end10 = await where(); await sleep(1000);
  check('coming back to a tab is the same play', once === before + 1 && end10 > 14 && (await plays('Coast drive 10.mp4')) === once, `${before} ${once} ${await plays('Coast drive 10.mp4')}, at ${end10}`);

  // The end of a video
  await key('Ctrl+TAB');
  check('at the first again', await goes('Coast drive 1'), (await tabs()).on); await h.plays('Coast drive 1.mp4');
  const ended = () => soon(() => mpv('get_property', 'eof-reached'), 60000);
  await key('9'); const end = await ended(); await sleep(1500);
  check('without autoplay it stays at the end', end && (await mpv('get_property', 'eof-reached')) && await on('Coast drive 1'));
  await key('a');
  check('turned on at the end, the next tab plays', await goes('Coast drive 2'), (await tabs()).on); await h.plays('Coast drive 2.mp4'); await shot('t3-autoplay');
  await key('9');
  check('with autoplay the next tab plays', await goes('Coast drive 10', 60000), (await tabs()).on); await h.plays('Coast drive 10.mp4');
  await key('9'); await soon(async () => !(await on('Coast drive 10')), 60000); await sleep(500);
  const after = await tabs();
  check('after the last tab, on through the list', after.n === 3 && after.on !== 'Coast drive 10', after.names);

  await key('Ctrl+w');
  check('Ctrl+W closes one and plays another', await many(2) && await visible(), (await tabs()).names);
  await move(w >> 1, 200); await move(tabX(0), tabY); await sleep(80); await key('MBTN_MID');
  check('so does a middle-click on a tab', await many(1), (await tabs()).names);
  await key('Ctrl+w');
  check('closing the last one closes the player', await many(0) && await soon(hidden)); await h.calm();

  }
  if (part('wait')) {
  // Out of sight
  for (const n of ['Coast drive 1', 'Coast drive 2']) { await press(n, 'middle'); await h.calm(); }
  await h.run(`document.querySelector('.hz-tab-main').click()`); await soon(visible); await h.plays('Coast drive');
  if (only) await key('a'); // (the first part turned Autoplay on)
  // As Hizou comes: a tab that's gone to waits, and one that Autoplay goes on to doesn't.
  await h.invoke('set_tabs_wait', { on: true });
  const stands = async (name) => { await goes(name); await soon(async () => String(await mpv('get_property', 'path')).includes(name + '.mp4') && (await where()) != null); await sleep(500); const a = await where(); await sleep(1500); return (await mpv('get_property', 'pause')) && (await where()) === a; };
  const first = (await tabs()).on, other = first === 'Coast drive 1' ? 'Coast drive 2' : 'Coast drive 1', before2 = await plays(other + '.mp4');
  await key('Ctrl+TAB');
  check('a tab that is gone to waits', await stands(other), other);
  check('and doesn\'t count', (await plays(other + '.mp4')) === before2);
  await key('Ctrl+1'); check('by its number too', await stands('Coast drive 1'));
  await key('SPACE'); await soon(async () => !(await mpv('get_property', 'pause'))); await key('9'); await goes('Coast drive 2', 60000);
  check('Autoplay plays the next tab', await soon(async () => !(await mpv('get_property', 'pause'))) && await on('Coast drive 2'), (await tabs()).on);
  await key('ESC'); await soon(hidden); await h.calm();
  await h.run(`document.querySelector('.hz-tab-main').click()`); await soon(visible); check('from the library as well', await stands('Coast drive 1'));
  await key('ESC'); await soon(hidden); await h.calm();
  await h.run(`const l=await window.__TAURI_INTERNALS__.invoke('library'), q=l.rows.filter(r=>/^Coast drive/.test(r[5])).map(r=>r[0]); await window.__TAURI_INTERNALS__.invoke('play',{queue:q,at:q.indexOf(l.rows.find(r=>r[5]==='Coast drive 1.mp4')[0]),from:null})`);
  check('but a video opened from the library plays', await soon(async () => !(await mpv('get_property', 'pause'))) && await h.plays('Coast drive 1.mp4'));
  // Repeat: it starts over, and stays on for the next one.
  await key('r'); await key('9'); check('close to the end', await soon(async () => (await where()) > 25), await where()); check('Repeat starts it again', await soon(async () => { const t = await where(); return t !== null && t < 10; }, 60000) && await on('Coast drive 1'), await where());
  await key('r');
  await input('key 0x78');
  const shut = await soon(async () => (await h.invoke('tabs_open')).length === 0 && (await strip()) === '');
  // Failed once on a full PC (2026-12-23), and nothing said which half of it was missing.
  const state = async () => JSON.stringify({ tabs: (await h.invoke('tabs_open')).length, strip: await strip(), playing: !!(await mpv('get_property', 'path')), small: await h.invoke('plugin:window|is_minimized', { label: 'main' }), player: await input('visible; enabled; focus') });
  check('F9 closes every tab', shut, shut ? '' : await state().catch(String));
  }
  check('no errors in the page', h.errors.length === 0, h.errors.join(' | '));
} catch (e) { fails++; console.log('FAIL', e.stack); await h.shot(work + '/fail.png').catch(() => {}); }
await h.close();
console.log(fails ? `${fails} failed` : 'all good');
process.exit(fails ? 1 : 0);
