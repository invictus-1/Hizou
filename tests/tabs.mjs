// Checks tabs and autoplay, on the library tests/tour.mjs left: node tests/tabs.mjs <work folder>
import { execFileSync } from 'node:child_process';
import { connect } from 'node:net';
import { launch, sleep } from './drive.mjs';

const work = process.argv[2];
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const h = await launch(work + '/tour-data');
const ps = (file, ...a) => execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', `tests/${file}`, '-ProcessId', String(h.app.pid), ...a]).toString().trim().split(/\r?\n/);
const input = (what) => ps('player-input.ps1', '-Do', what);
let line;
/** The player's own way in (player.rs), as Windows says a posted mouse isn't over the window. */
const mpv = async (...command) => {
  line ??= await new Promise((ok, no) => { const c = connect('\\\\.\\pipe\\hizou-test-9333', () => ok(c)).on('error', no).on('data', () => {}); });
  line.write(JSON.stringify({ command }) + '\n'); await sleep(80);
};
const key = (k) => mpv('keypress', k), move = (x, y) => mpv('mouse', x, y);
const shot = (name) => ps('window-shot.ps1', '-Out', `${work}/${name}.png`);
const rows = () => h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).rows`);
const tabs = async () => { const all = await rows(), t = await h.invoke('tabs_open'); return { n: t.length, names: t.map((x) => all.find((r) => r[0] === x.file)?.[5].replace('.mp4', '')).join(), on: all.find((r) => r[0] === t.find((x) => x.on)?.file)?.[5].replace('.mp4', '') }; };
const strip = () => h.run(`return [...document.querySelectorAll('.hz-tab')].map(t=>t.textContent).join()`);
const press = (name, button) => h.run(`const c=[...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name').textContent===${JSON.stringify(name)}); c.scrollIntoView({block:'center'}); const r=c.getBoundingClientRect(); return [r.x+r.width/2,r.y+40]`)
  .then(async ([x, y]) => { for (const type of ['mousePressed', 'mouseReleased']) await h.send('Input.dispatchMouseEvent', { type, x, y, button, clickCount: 1 }); });
const visible = () => input('visible')[0] === 'True';
try {
  await h.until('window.__TAURI_INTERNALS__');
  await h.invoke('unlock', { pin: '2468' });
  await h.run(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"videos"}'); localStorage.setItem('hizou.sort','{"by":"name","desc":false,"seed":1}'); setTimeout(()=>location.reload(),50)`);
  await sleep(1500);
  await h.until(`document.querySelectorAll('.hz-card').length >= 5`);
  await sleep(1500);

  // Clicking a few, one after the other, without leaving the library
  for (const n of ['Coast drive 1', 'Coast drive 2', 'Coast drive 10']) { await press(n, 'middle'); await sleep(150); }
  await sleep(300);
  check('middle-click puts each in its own tab', (await strip()) === 'Coast drive 1,Coast drive 2,Coast drive 10', await strip());
  check('and the library stays in front', !visible());
  await press('Coast drive 2', 'middle'); await sleep(200);
  check('the same video again makes no second tab', (await tabs()).n === 3);
  await h.shot(work + '/t1-library.png');

  await h.run(`document.querySelector('.hz-tab-main').click()`); await sleep(1500);
  check('a tab opens the player', visible());
  const [w, ht] = input('size')[0].split(' ').map(Number);
  const dpi = await h.run('return devicePixelRatio');
  const tabX = (i) => Math.round((8 + 230 * i + 60) * dpi), tabY = Math.round(18 * dpi);
  await move(w >> 1, 200); await move(tabX(1), tabY); await sleep(300); shot('t2-player');
  await key('5'); await sleep(600);
  await move(tabX(1), tabY + 2); await move(tabX(1), tabY); await mpv('keydown', 'MBTN_LEFT'); await mpv('keyup', 'MBTN_LEFT'); await sleep(1200);
  check('clicking a tab in the player goes to it', (await tabs()).on === 'Coast drive 2', (await tabs()).on);
  await key('Ctrl+Shift+TAB'); await sleep(1500);
  check('Ctrl+Shift+Tab goes back', (await tabs()).on === 'Coast drive 1', (await tabs()).on);
  await key('ESC'); await sleep(900);
  check('Esc goes back to the library and keeps the tabs', !visible() && (await strip()).split(',').length === 3);
  const left = (await rows()).find((r) => r[5] === 'Coast drive 1.mp4')[19];
  check('a tab keeps its place', left > 10.5 && left < 17, left);
  await h.key('Tab', 'Tab', 9, 2); await sleep(1200);
  check('Ctrl+Tab in the library goes back to the last one', visible() && (await tabs()).on === 'Coast drive 1');

  // One viewing is one play, however often you come and go
  const plays = async (n) => (await rows()).find((r) => r[5] === n)[15];
  const before = await plays('Coast drive 10.mp4');
  await key('Ctrl+Shift+TAB'); await sleep(600);
  check('tabs go round', (await tabs()).on === 'Coast drive 10', (await tabs()).on);
  await key('0'); await sleep(12000);
  const once = await plays('Coast drive 10.mp4');
  for (let i = 0; i < 3; i++) { await key('Ctrl+TAB'); await sleep(900); } await sleep(12500);
  check('coming back to a tab is the same play', once === before + 1 && (await plays('Coast drive 10.mp4')) === once, `${before} ${once} ${await plays('Coast drive 10.mp4')}`);

  // The end of a video
  await key('Ctrl+TAB'); await sleep(900);
  check('at the first again', (await tabs()).on === 'Coast drive 1', (await tabs()).on);
  await key('9'); await sleep(5500);
  check('without autoplay it stays at the end', (await tabs()).on === 'Coast drive 1');
  await key('a'); await sleep(1200); shot('t3-autoplay');
  check('turned on at the end, the next tab plays', (await tabs()).on === 'Coast drive 2', (await tabs()).on);
  await key('9'); await sleep(6000);
  check('with autoplay the next tab plays', (await tabs()).on === 'Coast drive 10', (await tabs()).on);
  await key('9'); await sleep(8000);
  const after = await tabs();
  check('after the last tab, on through the list', after.n === 3 && after.on !== 'Coast drive 10', after.names);

  await key('Ctrl+w'); await sleep(900);
  check('Ctrl+W closes one and plays another', visible() && (await tabs()).n === 2, (await tabs()).names);
  await move(w >> 1, 200); await move(tabX(0), tabY); await key('MBTN_MID'); await sleep(900);
  check('so does a middle-click on a tab', (await tabs()).n === 1, (await tabs()).names);
  await key('Ctrl+w'); await sleep(900);
  check('closing the last one closes the player', !visible() && (await tabs()).n === 0);

  // Out of sight
  for (const n of ['Coast drive 1', 'Coast drive 2']) { await press(n, 'middle'); await sleep(150); }
  await h.run(`document.querySelector('.hz-tab-main').click()`); await sleep(900);
  input('key 0x78'); await sleep(1000);
  check('F9 closes every tab', (await h.invoke('tabs_open')).length === 0 && (await strip()) === '');
  check('no errors in the page', h.errors.length === 0, h.errors.join(' | '));
} catch (e) { fails++; console.log('FAIL', e.stack); await h.shot(work + '/fail.png').catch(() => {}); }
line?.destroy();
await h.close();
console.log(fails ? `${fails} failed` : 'all good');
process.exit(fails ? 1 : 0);
