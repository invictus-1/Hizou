// Tabs as in a browser, the strip of little pictures and the wall, with real keys and a real mouse. Only in a test PC,
// on the library tests/tour.mjs left: node tests/browser-tabs.mjs <work folder>
import { spawn } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
import { launch, sleep, soon } from './drive.mjs';

const work = process.argv[2];
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const h = await launch(work + '/tour-data');
// One helper for all of it: starting PowerShell for each key took a second or two.
const hands = spawn('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', 'tests/real-input.ps1', '-ProcessId', String(h.app.pid)], { stdio: ['pipe', 'pipe', 'inherit'] });
const answers = createInterface({ input: hands.stdout })[Symbol.asyncIterator]();
/** Does it, and gives what it says, piece by piece. */
const began = Date.now();
const real = async (what) => { if (process.env.HZ_SAY) console.log(((Date.now() - began) / 1000).toFixed(1), what); hands.stdin.write(what + '\n'); for (;;) { const { value, done } = await answers.next(); if (done) throw Error('the helper for keys and mouse is gone'); if (value.endsWith('#')) return value.slice(0, -1).split('|'); } };
const shot = (name) => h.photo(`${work}/${name}.png`);
const mpv = h.mpv, where = () => mpv('get_property', 'time-pos');
const rows = () => h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).rows`);
const tabs = async () => { const all = await rows(), t = await h.invoke('tabs_open'), name = (x) => all.find((r) => r[0] === x?.file)?.[5].replace('.mp4', '').replace('Coast drive ', ''); return { order: t.map(name).join(), on: name(t.find((x) => x.on)) }; };
const order = (want) => soon(async () => (await tabs()).order === want, 8000), on = (want) => soon(async () => (await tabs()).on === want, 8000);
const strip = () => h.run(`return [...document.querySelectorAll('.hz-tab')].map(t=>t.textContent.replace('Coast drive ','')).join()`);
const visible = async () => (await real('visible'))[0] === 'True', shut = () => soon(async () => !(await visible()), 5000), open = () => soon(visible, 5000);
const middle = (name) => h.run(`const c=[...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name').textContent===${JSON.stringify(/^\d+$/.test(name) ? 'Coast drive ' + name : name)}); c.scrollIntoView({block:'center'}); const r=c.getBoundingClientRect(); return [r.x+r.width/2,r.y+r.height/3]`)
  .then(async ([x, y]) => { for (const type of ['mousePressed', 'mouseReleased']) await h.send('Input.dispatchMouseEvent', { type, x, y, button: 'middle', clickCount: 1 }); await h.calm(); });
try {
  await h.invoke('unlock', { pin: '2468' }).catch(() => {});
  await h.invoke('set_tabs_wait', { on: false }); // (tabs.mjs looks at the other way)
  await h.invoke('tab_close', { id: null });
  await h.reload(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"videos"}'); localStorage.setItem('hizou.sort','{"by":"name","desc":false,"seed":1}')`);
  await h.until(`document.querySelectorAll('.hz-card').length >= 5`); await h.calm();
  const names = (await h.run(`return [...document.querySelectorAll('.hz-card')].map(c=>c.querySelector('.hz-name').textContent)`)).filter((n) => n.startsWith('Coast drive ')).map((n) => n.slice(12));
  console.log('videos', names.join());
  for (const n of ['1', '2', '10']) await middle(n);
  check('three tabs', (await strip()) === '1,2,10', await strip());
  const dpi = await h.run('return devicePixelRatio'), px = (n) => Math.round(n * dpi);
  await real('front');

  // ---- Alt alone: Windows' hidden menu stopped the whole page until the next key, and took that one (until 1.6.2)
  const alive = () => Promise.race([h.run('return 1'), sleep(2500).then(() => 0)]);
  await real('key alt'); check('Alt alone stops nothing', (await alive()) === 1);
  await real('key f10'); check('nor does F10', (await alive()) === 1);

  // ---- Ctrl+Tab, as from a keyboard. It "sometimes works, sometimes doesn't"
  const mids = () => h.run(`return [...document.querySelectorAll('.hz-tab')].map(t=>{const r=t.getBoundingClientRect(); return [r.x+r.width/2-10,r.y+r.height/2]})`);
  const ring = ['1', '2', '10'];
  let at = 0, missed = [], slowest = 0;
  const press = async (what, way, after) => {
    const want = ring[(at + way + 3) % 3];
    await real(`key ${what}`);
    // The first time a video opens can take seconds without a graphics card. A key that got lost never comes.
    const since = Date.now();
    if (await soon(async () => (await tabs()).on === want, 8000)) { at = ring.indexOf(want); slowest = Math.max(slowest, Date.now() - since); }
    else { const is = (await tabs()).on; missed.push(`${after}: ${what} gave ${is}, not ${want}; the keyboard was at ${(await real('focus'))[0]}`); at = ring.indexOf(is); }
  };
  let [first] = await mids();
  await real(`click ${px(first[0])} ${px(first[1])}`); await open(); await h.plays('Coast drive 1.mp4');
  const log = `${work}/player.log`; await mpv('set_property', 'log-file', log);
  for (let i = 0; i < 4; i++) await press('ctrl+tab', 1, 'opened with a click');
  const [w, ht] = (await real('size'))[0].split(' ').map(Number);
  await real(`click ${w >> 1} ${ht >> 1}`); await sleep(400);
  for (let i = 0; i < 3; i++) await press('ctrl+tab', 1, 'after a click on the picture');
  for (let i = 0; i < 3; i++) await press('ctrl+shift+tab', -1, 'backwards');
  await real('away'); await real('front');
  for (let i = 0; i < 3; i++) await press('ctrl+tab', 1, 'after another window was in front');
  await real('away'); await real(`click ${w >> 2} ${ht >> 1}`); await sleep(400);
  for (let i = 0; i < 3; i++) await press('ctrl+tab', 1, 'after clicking back into Hizou from another window');
  for (let i = 0; i < 3; i++) { await real('key alt'); await sleep(300); await press('ctrl+tab', 1, 'after Alt alone, in the player'); }
  for (let i = 0; i < 2; i++) { await real('key esc'); await shut(); await real('key ctrl+tab'); await open(); await sleep(600); await press('ctrl+tab', 1, 'library and back with the keyboard'); }
  // Ctrl held down, Tab again and again
  await real('down ctrl; key tab; wait 150; key tab; wait 150; key tab; wait 150; key tab; up ctrl');
  if (!(await on(ring[(at + 4) % 3]))) missed.push(`four quick ones gave ${(await tabs()).on}, not ${ring[(at + 4) % 3]}`); at = ring.indexOf((await tabs()).on);
  // Round and round, faster than the little pictures can follow: it once crashed, or left the player without keys
  for (let i = 0; i < 12; i++) await real('down ctrl; key tab; wait 20; key tab; wait 60; key tab; wait 20; key tab; wait 60; key tab; up ctrl');
  for (let i = 0; i < 4; i++) { await real('key esc'); await shut(); await real('key ctrl+tab'); await open(); }
  await sleep(600); at = ring.indexOf((await tabs()).on);
  const keys = (await mpv('get_property', 'input-bindings')).length; if (keys < 40) missed.push(`after going round fast the player has only ${keys} keys left`);
  await press('ctrl+tab', 1, 'after going round fast');
  if (missed.length) { // what the player is like then
    const is = {}; for (const p of ['focused', 'mouse-pos', 'pause', 'idle-active', 'core-idle', 'vo-configured', 'estimated-display-fps', 'vo-delayed-frame-count', 'osd-dimensions']) is[p] = await mpv('get_property', p).catch((e) => e.message);
    console.log('     the player: ' + JSON.stringify(is) + '\n     its keys: ' + JSON.stringify((await mpv('get_property', 'input-bindings').catch(() => [])).filter?.((b) => /TAB/i.test(b.key))));
    if (existsSync(log)) console.log('     its log: ' + readFileSync(log, 'utf8').split('\n').filter((l) => /\[[ef]\]|lua|exit|traceback|player\.lua/i.test(l)).slice(-25).join('\n       '));
    await shot('b0-missed');
  }
  check('Ctrl+Tab works every time', missed.length === 0, `the slowest took ${slowest} ms` + missed.map((m) => '\n     ' + m).join(''));

  // ---- the other ways there
  await real('key ctrl+1'); check('Ctrl+1 goes to the first', await on('1')); await h.plays('drive 1.mp4');
  await real('key ctrl+9'); check('Ctrl+9 goes to the last', await on('10')); await h.plays('drive 10.mp4');
  await real('key alt+left'); check('Alt+Left goes to the one before', await on('2')); await h.plays('drive 2.mp4');
  await real('key alt+right'); check('Alt+Right goes to the next', await on('10')); await h.plays('drive 10.mp4');
  await real('key alt+shift+left'); check('Alt+Shift+Left moves it', await order('1,10,2') && await on('10'), JSON.stringify(await tabs()));
  await real('key alt+shift+right'); check('and Alt+Shift+Right back', await order('1,2,10'), JSON.stringify(await tabs()));

  // ---- the mouse on the player's tabs
  const tab = (i) => px(120 + 230 * i + 60), y = px(18);
  await real(`move ${w >> 1} ${px(200)}; drag ${tab(0)} ${y} ${tab(2) + px(20)} ${y}`);
  check('dragging moves a tab', await order('2,10,1') && await on('1'), JSON.stringify(await tabs()));
  await real(`move ${w >> 1} ${px(200)}; click ${tab(1)} ${y}`); check('a click goes to one', await on('10')); await h.plays('drive 10.mp4'); await sleep(700);
  await real(`move ${w >> 1} ${px(200)}; move ${tab(2)} ${y}`); await shot('b1-player');
  await mpv('keypress', 'MBTN_RIGHT'); await sleep(300); await shot('b2-menu');
  await real(`click ${tab(2) + px(40)} ${y + px(6 + 17)}`); check('its menu closes it', await order('2,10'), JSON.stringify(await tabs()));
  await real('key ctrl+shift+t'); check('Ctrl+Shift+T brings it back where it was', await order('2,10,1') && await on('1'), JSON.stringify(await tabs())); await h.plays('drive 1.mp4');

  // ---- the strip
  await mpv('set_property', 'pause', true); await mpv('seek', 2, 'absolute'); await sleep(2500);
  await real(`move ${w >> 1} ${ht - px(60)}`); await sleep(1500); await shot('b3-strip');
  const was = await where(); await real(`click ${(w >> 1) + px(400)} ${ht - px(60)}`); await sleep(900);
  const now = await where(); check('a click on a little picture goes there', now > was + 3, `${was} to ${now}`);
  const loud = await mpv('get_property', 'volume'); await real(`wheel ${w >> 1} ${ht - px(60)} -240`); await sleep(500); await shot('b4-scrolled');
  check('the wheel over it leaves the volume alone', loud === await mpv('get_property', 'volume'));
  // On the picture it goes through the video: these are short, so a second a notch.
  await mpv('seek', 10, 'absolute+exact'); await sleep(700); const from = await where(); await real(`wheel ${w >> 1} ${ht >> 1} -120`);
  const on1 = await soon(async () => { const t = await where(); return t > from + 0.7 && t < from + 1.3; }, 4000), after = await where();
  check('on the picture, down goes on in the video', on1, `${from} to ${after}`);
  await real(`wheel ${w >> 1} ${ht >> 1} 120`); check('and up goes back', await soon(async () => Math.abs((await where()) - from) < 0.2, 4000), await where());
  check('without a word to the volume, still paused', loud === await mpv('get_property', 'volume') && await mpv('get_property', 'pause')); await mpv('seek', now, 'absolute+exact'); await sleep(300);
  await real('key t'); await sleep(400); await real(`move ${w >> 1} ${ht >> 1}`); await sleep(300); await shot('b5-no-strip');
  await real('key t'); await sleep(300);

  // ---- back for more, and on
  await real(`move ${w >> 1} ${px(200)}; click ${px(50)} ${y}`);
  check('the Library tab leads to the library', await shut() && (await strip()) === '2,10,1', await strip()); await h.calm();
  const left = await where();
  await middle('Waves'); check('a fourth joins them', (await strip()) === '2,10,1,Waves', await strip());
  await h.shot(work + '/b6-library.png');
  const ends = await mids(); await real(`drag ${px(ends[0][0])} ${px(ends[0][1])} ${px(ends[2][0]) + 20} ${px(ends[2][1])}`); await h.calm();
  check('dragging moves one in the library too', (await strip()).startsWith('10,1,2') && (await tabs()).order.startsWith('10,1,2') && !(await visible()), await strip());
  await real('key ctrl+2'); check('Ctrl+2 goes to the second from the library', await open() && await on('1')); await h.plays('drive 1.mp4');
  check('where it was', Math.abs((await where()) - now) < 4, `${now} ${await where()} ${left}`);
  await real('key esc'); await shut(); await h.calm();

  // ---- the wall
  // Where nothing can make previews, the little pictures step along instead: both count, and films are looked at closer.
  const films = () => h.run(`return [...document.querySelectorAll('.hz-live')].map(v=>v.tagName==='VIDEO'?[v.paused,v.currentTime,v.classList.contains('on')]:[false,1,true,v.style.backgroundPosition])`);
  const still = async () => { const a = await films(); await sleep(1600); const b = await films(); return a.length > 0 && a.length === b.length && a.every((v, i) => v[0] || v[3] === b[i][3] && v[3]); };
  check('no wall unless asked', (await films()).length === 0);
  await real('key w'); const cards = await h.run(`return [...document.querySelectorAll('.hz-card')].filter(c=>{const r=c.getBoundingClientRect(); return r.top<innerHeight&&r.bottom>0&&c.querySelector('.hz-badge')}).length`);
  const all = await soon(async () => { const f = await films(); return f.length >= Math.min(3, cards) && f.every((v) => !v[0] && v[1] > 0.2 && v[2]) && f; }, 15000);
  check('every video in sight plays', !!all, `${cards} cards, ${(await films()).filter((v) => !v[3]).length} films`); await h.shot(work + '/b7-wall.png');
  await real('key ctrl+1'); await open(); await h.plays('Coast drive');
  check('it rests behind a video', await soon(still));
  await real('key esc'); check('and goes on after it', await soon(async () => (await films()).length > 0 && (await films()).every((v) => !v[0]) && !(await still())));
  await real('key w'); check('W ends it', await soon(async () => (await films()).length === 0));
  check('no errors in the page', h.errors.length === 0, h.errors.join(' | '));
} catch (e) { fails++; console.log('FAIL', e.stack); await h.shot(work + '/fail.png').catch(() => {}); }
hands.stdin.end();
await h.close();
console.log(fails ? `${fails} failed` : 'all good');
process.exit(fails ? 1 : 0);
