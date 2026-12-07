// Duplicates, smart collections, More like this, the slideshow and Surprise me, on copies of a few
// pictures: node tests/dupes.mjs <folder with a few pictures> <empty work folder>. Needs ffmpeg.
// Leaves a few pictures in the Recycle Bin.
import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { launch, sleep } from './drive.mjs';
const [from, work] = process.argv.slice(2).map((p) => resolve(p));
const data = work + '/data', pics = resolve(work, 'pics');
if (existsSync(data)) throw new Error('Use an empty work folder');
for (const d of [data, pics, pics + '/more']) mkdirSync(d, { recursive: true });
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const ff = (...a) => execFileSync('ffmpeg', ['-v', 'error', '-y', ...a]);
const all = readdirSync(from).filter((f) => /\.(jpe?g|png)$/i.test(f)).slice(0, 10);
for (const f of all) cpSync(`${from}/${f}`, `${pics}/${f}`);
ff('-i', `${pics}/${all[0]}`, '-vf', 'scale=500:-1', '-q:v', '12', `${pics}/more/smaller.jpg`);
ff('-i', `${pics}/${all[1]}`, `${pics}/more/other format.png`);
cpSync(`${pics}/${all[2]}`, `${pics}/more/exact copy.jpg`);
ff('-f', 'lavfi', '-i', 'testsrc2=s=1280x720:d=20:r=25', '-pix_fmt', 'yuv420p', `${pics}/clip.mp4`);
ff('-i', `${pics}/clip.mp4`, '-vf', 'scale=640:-2', '-crf', '32', `${pics}/more/clip small.mkv`);
ff('-f', 'lavfi', '-i', 'mandelbrot=s=1280x720:r=25', '-t', '20', '-pix_fmt', 'yuv420p', `${pics}/unlike.mp4`);

const h = await launch(data);
const nav = (text) => h.run(`const b=[...document.querySelectorAll('.hz-side button')].find(b=>b.querySelector('span')?.textContent===${JSON.stringify(text)}); if(!b) throw new Error('no '+${JSON.stringify(text)}); b.click()`);
const button = (text, within = 'body') => h.run(`const b=[...document.querySelectorAll(${JSON.stringify(within + ' button')})].find(b=>b.textContent.trim()===${JSON.stringify(text)}||b.ariaLabel===${JSON.stringify(text)}); if(!b) throw new Error('no button '+${JSON.stringify(text)}); b.click()`);
const names = () => h.run(`return [...document.querySelectorAll('.hz-dupe')].map((d) => [...d.querySelectorAll('.hz-dupe-one b')].map((b) => b.textContent))`);
const title = () => h.run(`return document.querySelector('.hz-trail').textContent`);
const type = (sel, text) => h.run(`const e=document.querySelector(${JSON.stringify(sel)}); e.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(e,${JSON.stringify(text)}); e.dispatchEvent(new Event('input',{bubbles:true}))`);
try {
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.run(`localStorage.setItem('hizou.home', 'false')`);
  await h.invoke('add_root', { path: pics });
  await h.run(`setTimeout(() => window.__TAURI_INTERNALS__.invoke('remap'), 50)`); await sleep(1500);
  await h.until(`document.querySelectorAll('.hz-card').length && !document.querySelector('.hz-job')`, 120000);
  await sleep(1500); await h.until(`!document.querySelector('.hz-job')`, 120000);

  await nav('Duplicates'); await sleep(300);
  await button('Find duplicates', '.hz-dupes');
  await h.until(`/sets? of duplicates/.test(document.querySelector('.hz-dupes h2').textContent)`, 60000); await sleep(500);
  await h.shot(work + '/1-found.png');
  const found = await names(), stem = (i) => all[i].replace(/\.[^.]+$/, '');
  check('finds each one once', found.length === 4, JSON.stringify(found));
  const set = (n) => found.find((g) => g.includes(n)) ?? [];
  check('another size', set('smaller')[0] === stem(0)); check('another format', set('other format').includes(stem(1)));
  check('an exact copy', set('exact copy').includes(stem(2))); check('a video saved again', set('clip small')[0] === 'clip');

  const rows = async () => (await h.invoke('library')).rows;
  const small = (await rows()).find((r) => r[5] === 'smaller.jpg');
  await h.invoke('count_o', { item: small[1], up: true });
  await h.run(`const d=[...document.querySelectorAll('.hz-dupe')].find((d) => d.textContent.includes('smaller')); d.querySelector('.gz-btn-primary').click()`);
  await h.until(`document.querySelectorAll('.hz-dupe').length === 3`);
  check('keeps the best, with the history', !existsSync(`${pics}/more/smaller.jpg`) && existsSync(`${pics}/${all[0]}`) && (await rows()).find((r) => r[5] === all[0])[17] === 1);
  await h.run(`const d=[...document.querySelectorAll('.hz-dupe')].find((d) => d.textContent.includes('clip small')); [...d.querySelectorAll('button')].find((b) => b.textContent === 'Not duplicates').click()`);
  await h.until(`document.querySelectorAll('.hz-dupe').length === 2`);
  await button('Delete all exact copies'); await sleep(200); await h.shot(work + '/2-ask.png'); await button('Delete', '.hz-dialog');
  await h.until(`document.querySelectorAll('.hz-dupe').length === 1`);
  check('only the exact copy went', existsSync(`${pics}/more/other format.png`) && existsSync(`${pics}/more/clip small.mkv`) && readdirSync(pics + '/more').length === 2 && all.every((f) => existsSync(`${pics}/${f}`)));
  await button('Look again', '.hz-dupes'); await sleep(2500);
  check('looking again respects "Not duplicates"', (await names()).length === 1, JSON.stringify(await names()));

  // A saved search fills itself
  const items = (await rows()).filter((r) => !r[11]);
  const id = (n) => items.find((r) => r[5] === all[n])[1];
  for (const [name, list] of [['sunset', [3, 4, 5]], ['lake', [3, 4]], ['city', [6]]]) await h.invoke('tag_items', { items: list.map(id), name, on: true });
  await h.run(`setTimeout(() => window.__TAURI_INTERNALS__.invoke('remap'), 50)`); await sleep(2500);
  await nav('Images'); await sleep(300); await type('.hz-search input', 'sunset'); await sleep(400);
  await button('Save search'); await sleep(200); await type('.hz-dialog input', 'Evenings'); await h.shot(work + '/3-save.png'); await button('Save', '.hz-dialog'); await sleep(600);
  check('a saved search', (await title()).startsWith('Evenings3 files'), await title());
  await h.invoke('tag_items', { items: [id(7)], name: 'sunset', on: true });
  await h.run(`setTimeout(() => window.__TAURI_INTERNALS__.invoke('remap'), 50)`); await sleep(2500);
  await nav('Evenings'); await sleep(300);
  check('new files join it', (await title()).startsWith('Evenings4 files'), await title());

  // More like this
  await h.run(`document.querySelector('[data-file="${items.find((r) => r[5] === all[3])[0]}"]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 300, clientY: 300 }))`); await sleep(200);
  await button('More like this', '.hz-menu'); await sleep(500);
  await h.shot(work + '/4-like.png');
  const like = await h.run(`return [...document.querySelectorAll('.hz-card .hz-name')].map((n) => n.textContent)`);
  check('the most alike first', like[0] === stem(4) && like.length === 3, like.join());

  // Slideshow
  await h.run(`localStorage.setItem('hizou.pace', '"2"')`);
  await nav('Images'); await sleep(300); await button('Slideshow'); await sleep(800);
  const at = () => h.run(`return document.querySelector('.hz-viewer-n')?.textContent`);
  const a = await at(); await sleep(2600); const b = await at();
  check('the slideshow moves on', a && b && a !== b, `${a} > ${b}`);
  await h.shot(work + '/5-show.png');
  const [tall, screenTall, focus] = await h.run(`return [innerHeight, screen.height, document.hasFocus()]`);
  check('and fills the screen', tall === screenTall, `${tall} of ${screenTall}, focus ${focus}`);
  const play = () => h.run(`return [...document.querySelectorAll('[aria-label*="(P)"]')].map((b) => b.ariaLabel).join()`), before = await play();
  await h.key('p', 'KeyP', 80); await sleep(200); const c = await at(), after = await play(); await sleep(2600); const d = await at();
  check('P stops it', d === c, `${c} > ${d}, ${before} > ${after}`);
  await h.key('Escape', 'Escape', 27); await sleep(600);
  await h.key('r', 'KeyR', 82); await sleep(600);
  check('R opens something', !!(await at())); await h.key('Escape', 'Escape', 27); await sleep(400);
  check('no errors', !h.errors.length, h.errors.slice(0, 3).join(' | '));
} catch (e) { fails++; console.log('FAIL', e.message); await h.shot(work + '/failed.png').catch(() => {}); }
await h.close();
console.log(fails ? `${fails} failed` : 'All good');
process.exit(fails ? 1 : 0);
