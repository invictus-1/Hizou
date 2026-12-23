// The Bin and the strip of small pictures on the PC, on a copy of a demo library: node tests/bin.mjs <demo library folder> <work folder> [page | stops]
// The program is stopped in the middle of restoring and of deleting too. Needs `npx tauri build --no-bundle` first.
import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { launch, sleep, soon } from './drive.mjs';

const [demo, root, only] = process.argv.slice(2), part = (p) => !only || only === p;
const work = join(root, 'b' + Date.now()), data = join(work, 'data'), lib = join(work, 'lib'), vault = join(work, 'vault'), out = join(work, 'out');
for (const d of [data, vault, out]) mkdirSync(d, { recursive: true });
// (The part about stopping has one video: covers of more only take time.)
cpSync(demo, lib, { recursive: true, filter: (f) => only !== 'stops' || !/Travel|Clips[\\/](?!Waves)/.test(relative(demo, f)) }); // (without the filter, Node stops without a word on folders with Japanese names)
// More pictures, so that stopping lands in the middle.
for (let i = 1; i <= 120; i++) cpSync(join(demo, 'Sketchbook', 'Fox.png'), join(lib, 'Many', `Copy ${i}.png`));
const PASSWORD = 'moon rabbit 12';
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const walk = (d) => (existsSync(d) ? readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(d, e.name)) : [join(d, e.name)])) : []);
const hash = (f) => createHash('sha256').update(readFileSync(f)).digest('hex');
const was = new Map(walk(lib).map((f) => [relative(lib, f), hash(f)]));

let h = await launch(data);
const rows = () => h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).rows`);
const idle = async (ms = 180000) => { if (!(await soon(async () => !(await h.invoke('vault_status')).running, ms))) throw new Error('A job took too long'); await h.calm(); };
const page = async (t) => { await h.reload(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view',${JSON.stringify(JSON.stringify({ t }))})`); await h.until(`document.querySelector('.hz-side')`); await h.calm(); };
const enter = async () => { await h.until(`document.querySelector('#wl-field')`); await h.invoke('gate_enter', { password: PASSWORD }); await h.reload(); await h.until(`document.querySelector('.hz-side,.hm')`, 30000); };
const press = (text, where = 'document') => h.run(`const b=[...${where}.querySelectorAll('button')].find(b=>b.textContent.trim().startsWith(${JSON.stringify(text)})&&!b.disabled); if(!b) return false; b.click(); return true`);
const bin = async () => (await h.invoke('bin_list')).all;
const names = (l) => l.map((b) => b.name).sort().join();
const shot = (n) => h.shot(join(work, n + '.png'));

try {
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.invoke('add_root', { path: lib });
  await h.remap(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"images"}')`);
  await h.until(`document.querySelectorAll('.hz-card').length >= 5`); await h.until(`!document.querySelector('.hz-job')`, 200000); await h.calm();
  await page('bin'); await shot('1-empty');
  check('an empty Bin says what it is for', /stays here for 30 days/.test(await h.run(`return document.querySelector('.hz-bin').textContent`)));

  await h.invoke('gate_set', { old: '', new: PASSWORD });
  const key = await h.invoke('vault_begin', { password: PASSWORD }); await h.invoke('vault_confirm', { recovery: key }); await idle(); await h.until(`document.querySelector('.hz-side,.hm')`);
  await h.invoke('vault_folder', { path: vault });
  const id = (await h.invoke('vault_status')).roots[0].id;
  await h.invoke('vault_guard', { root: id, guard: 2 }); await h.invoke('vault_encrypt'); await idle();
  await h.invoke('vault_remove_originals', { password: PASSWORD, forGood: true }); await idle();
  let now = await rows(); const all = now.length;
  check('everything is only in Hizou', now.every((r) => r[23] === 2) && !walk(lib).length, `${all} files, ${walk(lib).length} left outside`);
  const of = (n) => now.find((r) => r[5] === n);

  if (part('page')) {
  // One picture, one video, through the page
  await h.invoke('delete_files', { files: [of('Moth.jpg')[0], of('Waves.mp4')[0], of('Fox.png')[0]] });
  let b = await bin();
  check('three are in the Bin', names(b) === 'Fox.png,Moth.jpg,Waves.mp4' && b.every((x) => !x.older && x.until > Date.now() + 29.9 * 864e5), names(b));
  check('and out of the library', (await rows()).filter((r) => !r[11]).length === all - 3);
  await page('bin'); await h.until(`document.querySelectorAll('.hz-bin-card').length===3`); await h.calm(); await shot('2-bin');
  check('they show as pictures', await soon(() => h.run(`const l=[...document.querySelectorAll('.hz-bin-pic img')]; return l.length===3&&l.every(i=>i.naturalWidth>0)`)));
  await h.run(`[...document.querySelectorAll('.hz-bin-card')].find(c=>c.textContent.startsWith('Moth')||c.querySelector('b').textContent==='Moth.jpg').querySelector('.hz-bin-open').click()`); await h.calm(); await shot('3-one');
  check('a click shows it large', await soon(() => h.run(`const i=document.querySelector('.hz-dialog .hz-bin-pic img'); return !!i&&i.naturalWidth>300`)));
  check('and restores it', await press('Restore', `document.querySelector('.hz-dialog')`)); await h.until(`document.querySelectorAll('.hz-bin-card').length===2`); await h.calm();
  now = await rows(); check('it is back, still only in Hizou', !of('Moth.jpg')[11] && of('Moth.jpg')[23] === 2);
  await h.run(`[...document.querySelectorAll('.hz-bin-card')].find(c=>c.querySelector('b').textContent==='Fox.png').querySelector('.hz-bin-tick').click()`); await h.calm();
  await press('Delete now', `document.querySelector('.hz-bin-bar')`); await h.calm(); await shot('4-ask');
  check('deleting for good asks first', /can't be brought back/.test(await h.run(`return document.querySelector('.hz-dialog').textContent`)) && (await bin()).length === 2);
  await press('Delete for good', `document.querySelector('.hz-dialog')`); await h.until(`document.querySelectorAll('.hz-bin-card').length===1`);
  check('then it is gone, and only that one', names(await bin()) === 'Waves.mp4');
  // (To delete what isn't there counts as done, but nothing may be touched.)
  const made = ['v:99999', 'k:../../library.vdb', 'k:..\\..\\library.vdb', 'a:1/../x'], size = walk(vault).length, live = (await rows()).filter((r) => !r[11]).length;
  const r1 = await h.invoke('bin_restore', { keys: made }); await h.invoke('bin_delete', { keys: made });
  check('a made-up key reaches nothing', r1.done === 0 && r1.failed === made.length && existsSync(join(data, 'library.vdb')) && walk(vault).length === size && (await rows()).filter((r) => !r[11]).length === live && names(await bin()) === 'Waves.mp4');
  await h.invoke('bin_restore', { keys: (await bin()).map((x) => x.key) });

  }
  if (part('stops')) {
  // Stopped in the middle
  now = await rows(); const many = now.filter((r) => /^Copy /.test(r[5])).map((r) => r[0]), whole = now.filter((r) => !r[11]).length;
  const count = async () => { now = await rows(); const l = now.filter((r) => !r[11]).length, t = (await bin()).filter((x) => !x.older).length; return [l, t]; };
  for (const [what, ms] of [['deleting', 15], ['deleting', 60], ['restoring', 15], ['restoring', 60]]) {
    if (what === 'deleting') h.invoke('delete_files', { files: many }).catch(() => {});
    else { await h.invoke('delete_files', { files: many }).catch(() => {}); const keys = (await bin()).map((x) => x.key); h.invoke('bin_restore', { keys }).catch(() => {}); }
    await sleep(ms); await h.close(); h = await launch(data); await enter(); await idle();
    const [l, t] = await count();
    check(`stopped ${ms} ms into ${what}: every file is in the library or the Bin`, l + t === whole, `${l} + ${t} of ${whole}`);
    await h.invoke('bin_restore', { keys: (await bin()).map((x) => x.key) });
    const [m, u] = await count(); check('and everything can be brought back', m === whole && u === 0, `${m}, ${u}`);
  }
  // Deleting for good, stopped: what's left is whole.
  await h.invoke('delete_files', { files: many }); let keys = (await bin()).map((x) => x.key);
  h.invoke('bin_delete', { keys }).catch(() => {}); await sleep(25); await h.close(); h = await launch(data); await enter(); await idle();
  const left = await bin(), back = await h.invoke('bin_restore', { keys: left.map((x) => x.key) });
  check('stopped while deleting for good: the rest comes back', back.done === left.length && !back.failed, `${left.length} of ${many.length} were left, ${JSON.stringify(back)}`);
  const live = (await rows()).filter((r) => !r[11]).length; check('nothing else is missing', live === whole - many.length + left.length, `${live}`);
  }

  // Every byte
  const alive = (await rows()).filter((r) => !r[11]).length;
  await h.invoke('vault_export', { files: (await rows()).filter((r) => !r[11]).map((r) => r[0]), to: out }); await idle();
  const right = new Set(was.values()), wrong = walk(out).filter((f) => !right.has(hash(f)));
  check('what came back is the same to the byte', walk(out).length === alive && !wrong.length, `${walk(out).length} copies, ${wrong.length} wrong`);

  if (part('page')) {
  // The strip
  await page('images'); await h.until(`document.querySelectorAll('.hz-card').length>5`);
  await h.reload(`localStorage.setItem('hizou.taps','{"image":"open","video":"details"}')`); await h.until(`document.querySelectorAll('.hz-card').length>5`); await h.calm();
  await h.run(`document.querySelectorAll('.hz-card')[3].dispatchEvent(new MouseEvent('click',{bubbles:true,clientX:400,clientY:300}))`); await h.calm();
  if (!(await h.run(`return !!document.querySelector('.hz-viewer')`))) await h.run(`document.querySelectorAll('.hz-card')[3].dispatchEvent(new MouseEvent('dblclick',{bubbles:true}))`);
  await h.until(`document.querySelector('.hz-viewer .hz-film button.on')`); await h.calm(); await shot('5-strip');
  const spot = () => h.run(`return document.querySelector('.hz-viewer-n').textContent`);
  const first = await spot(); await h.run(`document.querySelector('.hz-film button.on').nextElementSibling.click()`); await h.calm();
  check('a small picture opens it', await soon(async () => parseInt(await spot()) === parseInt(first) + 1), `${first} → ${await spot()}`);
  await h.key('t', 'KeyT', 84); await h.calm(); check('T hides the strip', !(await h.run(`return !!document.querySelector('.hz-film')`))); await h.key('t', 'KeyT', 84); await h.calm();
  check('and shows it again', await h.run(`return !!document.querySelector('.hz-film button.on')`));
  }
  const odd = h.errors.filter((e) => !/Failed to load resource|vault\.localhost|favicon/.test(e)); check('no errors on the page', !odd.length, odd.slice(0, 3).join(' | '));
} catch (e) { fails++; console.log('FAIL stopped: ' + (e.stack ?? e)); await shot('x').catch(() => {}); }
await h.close();
console.log(fails ? `${fails} failed` : 'all good', work);
process.exit(fails ? 1 : 0);
