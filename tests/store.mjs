// The vault's own folders on the PC, on made-up pictures only: node tests/store.mjs <empty work folder> [folders | stops 60,700 | older]
// Each part makes a library of its own, so they can run beside each other; without a name all of it runs, one after the other.
// Moves files in (kept, deleted for good; to the Recycle Bin is in files.mjs), makes, renames, moves, hides and deletes
// folders, takes files out again, and stops Hizou in the middle of both. Needs ffmpeg to make the pictures.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { launch, sleep, soon } from './drive.mjs';

const only = process.argv[3], part = (p) => !only || only === p, STOPS = (process.argv[4] ?? '60,250,700,1500').split(',').map(Number);
const work = resolve(process.argv[2]), data = join(work, 'data'), pics = join(work, 'pics'), vault = join(work, 'vault'), WORD = 'a made-up password';
for (const d of [data, join(pics, 'Sub'), vault]) mkdirSync(d, { recursive: true });
const NAMES = ['boat', 'cliff', 'dune', 'fern', 'hizou test bin', 'lake', 'reef'];
const ff = (...a) => execFileSync('ffmpeg', ['-v', 'error', '-y', ...a]);
NAMES.forEach((n, i) => ff('-f', 'lavfi', '-i', `testsrc2=s=800x600:r=1:d=1,hue=h=${i * 47}`, '-frames:v', '1', join(pics, n + '.jpg')));
if (part('stops')) ff('-f', 'lavfi', '-i', `testsrc2=s=1600x1200:r=40:d=1,hue=h=n*9`, '-frames:v', '40', '-start_number', '0', join(pics, 'Sub', 'many %02d.png'));
const sha = (f) => createHash('sha256').update(readFileSync(f)).digest('hex');
const before = Object.fromEntries(NAMES.map((n) => [n, sha(join(pics, n + '.jpg'))]));
const many = Object.fromEntries(readdirSync(join(pics, 'Sub')).map((n) => [n, sha(join(pics, 'Sub', n))]));

let fails = 0, h = await launch(data);
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const shot = (n) => h.shot(join(work, n + '.png'));
const button = (t, within = 'body') => h.run(`const b=[...document.querySelectorAll(${JSON.stringify(within + ' button')})].find(b=>b.textContent.trim().startsWith(${JSON.stringify(t)})||b.title===${JSON.stringify(t)}); if(!b) throw new Error('No button: '+${JSON.stringify(t)}); b.click()`);
const type = (sel, v) => h.run(`const i=document.querySelector(${JSON.stringify(sel)}); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(i,${JSON.stringify(v)}); i.dispatchEvent(new Event('input',{bubbles:true}))`);
const library = () => h.invoke('library'), rows = async () => (await library()).rows, row = async (n) => (await rows()).find((r) => r[5] === n);
const folder = async (path) => (await library()).folders.find((f) => f[4] === path);
const idle = async (ms = 120000) => { if (!(await soon(async () => !(await h.invoke('vault_status')).running, ms))) throw new Error('A job took too long'); await h.calm(); };
const said = (what, ms = 30000) => h.until(`document.querySelector('.hz-toast')?.textContent.includes(${JSON.stringify(what)})`, ms);
const menu = async (find, item) => { await h.run(`const e=${find}; if(!e) throw new Error('Nothing to right-click'); e.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:400,clientY:300}))`); await h.until(`document.querySelector('.hz-menu')`); await button(item, '.hz-menu'); await h.calm(); };
const card = (n) => `[...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name')?.textContent===${JSON.stringify(n)})?.querySelector('.hz-pic')`;
const tree = (n) => `[...document.querySelectorAll('.hz-tree')].find(c=>c.querySelector('span')?.textContent===${JSON.stringify(n)})`;
const way = (n) => h.run(`document.querySelectorAll('.st-ways button')[${n}].click()`);
const prefs = `localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"images"}'); localStorage.setItem('hizou.sort','{"by":"name","desc":false,"seed":1}')`;
const enter = async () => { await h.until(`document.querySelector('#wl-field')`); await type('#wl-field', WORD); await h.run(`document.querySelector('#wl-field').form.requestSubmit()`); await h.until(`document.querySelector('.hz-side')`, 30000); await h.calm(); await h.invoke('unlock', { pin: '2468' }); };

try {
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.run(prefs);
  await h.invoke('add_root', { path: pics });
  await h.remap();
  // On a busy PC the page asks for a picture between those two, before the new folder has its address. Only that error, and only from before here, doesn't count.
  h.errors.splice(0, h.errors.length, ...h.errors.filter((e) => !/ERR_NAME_NOT_RESOLVED https:\/\/lib-1\.hizou\.example\//.test(e)));
  await h.until(`document.querySelectorAll('.hz-card').length > 5 && !document.querySelector('.hz-job')`, 200000); await h.calm();

  let trips, r, l;
  if (part('folders')) {
  await menu(card('boat'), 'Move to the vault'); await said('Maximum security');
  check('without encryption it says what is needed', true);
  await h.invoke('gate_set', { old: '', new: WORD }); await h.invoke('vault_confirm', { recovery: await h.invoke('vault_begin', { password: WORD }) }); await idle();
  await h.reload(); await h.until(`document.querySelectorAll('.hz-card').length > 5`, 30000); await h.calm();
  await menu(card('boat'), 'Move to the vault'); await h.until(`document.querySelector('.st')`);
  await button('Move it here'); await h.until(`document.querySelector('.st .hz-wrong')`);
  check('without a place for the files it says so', true, await h.run(`return document.querySelector('.st .hz-wrong').textContent`));
  await button('Cancel', '.st'); await h.invoke('vault_folder', { path: vault });

  // A copy, in a new folder
  await menu(card('boat'), 'Move to the vault'); await h.until(`document.querySelector('.st')`); await h.calm(); await shot('1-into');
  await button('New folder', '.st'); await type('.st-new input', 'Trips'); await button('Make it', '.st');
  await h.until(`document.querySelector('.st-at b').textContent==='Trips'`); await way(1); await shot('2-copy');
  await button('Copy it here'); await said('Copied 1 file'); await h.calm();
  trips = (await folder('<Vault>\\Trips'))[0];
  let all = (await rows()).filter((r) => r[5] === 'boat.jpg');
  check('the copy is in the vault, the original where it was', all.length === 2 && all.some((r) => r[4] === trips && r[23] === 2) && sha(join(pics, 'boat.jpg')) === before.boat, JSON.stringify(all.map((r) => [r[4], r[23]])));

  // Deleted for good, with the password
  await menu(card('cliff'), 'Move to the vault'); await h.until(`document.querySelector('.st')`); await way(2); await type('.st input[type=password]', 'not it'); await button('Move it here');
  await h.until(`document.querySelector('.st .hz-wrong')`); check('a wrong password does nothing', existsSync(join(pics, 'cliff.jpg')));
  await type('.st input[type=password]', WORD); await button('Move it here'); await said('in the vault now'); await h.calm();
  r = await row('cliff.jpg'); check('the original is gone, and Hizou has it', !existsSync(join(pics, 'cliff.jpg')) && r[4] === trips && r[23] === 2, JSON.stringify([r?.[4], r?.[23]]));

  // At the top. (The Recycle Bin, which it offers first, is in files.mjs.)
  await menu(card('hizou test bin'), 'Move to the vault'); await h.until(`document.querySelector('.st')`); await button('Up one folder', '.st'); await h.calm();
  await h.until(`!document.querySelector('.hz-toast')`); // (the last one said the same)
  await way(2); await type('.st input[type=password]', WORD); await button('Move it here'); await said('in the vault now'); await h.calm();
  r = await row('hizou test bin.jpg'); check('to the top works', !existsSync(join(pics, 'hizou test bin.jpg')) && r[23] === 2 && r[4] === (await folder('<Vault>'))[0]);

  // Several at once, by selecting
  for (const n of ['dune', 'fern']) { await h.run(`${card(n)}.dispatchEvent(new MouseEvent('click',{bubbles:true,ctrlKey:true}))`); await h.calm(); }
  await shot('3-selected'); await button('To the vault', '.hz-picked'); await h.until(`document.querySelector('.st')`); await h.run(`[...document.querySelectorAll('.st-list button')].find(b=>b.textContent.startsWith('Trips')).click()`); await way(2); await type('.st input[type=password]', WORD); await button('Move them here'); await said('2 files'); await h.calm();
  check('two at once', !existsSync(join(pics, 'dune.jpg')) && !existsSync(join(pics, 'fern.jpg')) && (await row('dune.jpg'))[4] === trips);

  // Folders
  await h.run(`document.querySelector('.hz-side').scrollTop=1e5`);
  if (!(await h.run(`return !!${tree('Trips')}`))) await h.run(`${tree('Vault')}.querySelector('button').click()`); await h.calm();
  await menu(tree('Trips'), 'New folder in here'); await type('.st input', 'Japan'); await button('Make it', '.st'); await h.until(`!document.querySelector('.st')`); await h.calm();
  check('a folder in a folder', !!(await folder('<Vault>\\Trips\\Japan')));
  await h.run(`const t=${tree('Trips')}; if(!(${tree('Japan')})) t.querySelector('button').click()`); await h.calm(); await shot('4-tree');
  await menu(tree('Japan'), 'Rename'); await type('.st input', 'Kyoto'); await button('Rename', '.st'); await h.until(`!document.querySelector('.st')`); await h.calm();
  check('renamed', !!(await folder('<Vault>\\Trips\\Kyoto')));
  await menu(tree('Kyoto'), 'Move to another folder'); await h.until(`document.querySelector('.st')`); await button('Move it here'); await h.until(`!document.querySelector('.st')`); await h.calm();
  check('moved to the top', !!(await folder('<Vault>\\Kyoto')) && !(await folder('<Vault>\\Trips\\Kyoto')));
  await menu(tree('Kyoto'), 'Delete this folder'); await said('is gone'); check('an empty one can be deleted', !(await folder('<Vault>\\Kyoto')));
  await menu(tree('Trips'), 'Delete this folder'); await said("isn't empty"); check('one with files in it can not', !!(await folder('<Vault>\\Trips')));
  await menu(tree('Trips'), 'Hide it until'); await said('Set a PIN first');
  await h.invoke('set_pin', { old: '', new: '2468' }); await h.reload(); await h.until(`${tree('Trips')} || ${tree('Vault')}`, 30000); await h.calm();
  if (!(await h.run(`return !!${tree('Trips')}`))) { await h.run(`${tree('Vault')}.querySelector('button').click()`); await h.calm(); }
  await menu(tree('Trips'), 'Hide it until'); await said('with your PIN'); await h.invoke('lock'); await h.calm();
  l = await library(); check('hidden until the PIN', l.locked && !l.folders.some((f) => /Trips/.test(f[4])) && !l.rows.some((x) => x[5] === 'cliff.jpg') && l.rows.some((x) => x[5] === 'hizou test bin.jpg'));
  await h.invoke('unlock', { pin: '2468' }); await h.reload(); await h.until(`${tree('Vault')}`, 30000); await h.calm();
  l = await library(); check('and back with it', l.folders.some((f) => f[4] === '<Vault>\\Trips') && l.rows.some((x) => x[5] === 'cliff.jpg'));

  // The settings don't offer to do to these what they do to folders on a disk
  check('the vault is not among the ordinary folders', await h.run(`const i=window.__TAURI_INTERNALS__.invoke; const s=await i('vault_status'); const v=s.roots.find(r=>r.safe); try { await i('remove_root',{id:v.id}); return false } catch { return true }`));

  // Out again
  await h.run(`[...document.querySelectorAll('.hz-nav')].find(b=>b.textContent.trim()==='Images').click()`); await h.until(card('cliff')); await h.calm();
  await menu(card('cliff'), 'Rename'); await type('.st input', 'cliff at dawn'); await button('Rename', '.st'); await h.until(`!document.querySelector('.st')`); await h.calm();
  check('a file can be renamed', !!(await row('cliff at dawn.jpg')));
  await menu(card('cliff at dawn'), 'Take out of the vault'); await h.until(`document.querySelector('.st')`); await h.calm(); await shot('5-out'); await button('Take it out'); await said('out of the vault'); await h.calm();
  r = await row('cliff at dawn.jpg'); check('taken out, the same to the last byte', existsSync(join(pics, 'cliff at dawn.jpg')) && sha(join(pics, 'cliff at dawn.jpg')) === before.cliff && r[23] === 0, readdirSync(pics).join());

  } else {
    // The same start for the other parts, without the page.
    await h.invoke('gate_set', { old: '', new: WORD }); await h.invoke('vault_confirm', { recovery: await h.invoke('vault_begin', { password: WORD }) }); await idle();
    await h.invoke('vault_folder', { path: vault }); trips = await h.invoke('safe_make', { up: null, name: 'Trips' });
    const three = (await rows()).filter((x) => ['cliff.jpg', 'dune.jpg', 'fern.jpg'].includes(x[5])).map((x) => x[0]);
    await h.invoke('safe_in', { files: three, to: trips, keep: false, forGood: true, password: WORD }); await idle();
    await h.invoke('set_pin', { old: '', new: '2468' }); await h.invoke('safe_hide', { id: trips, on: true });
    check('three files are in the vault', (await rows()).filter((x) => x[4] === trips && x[23] === 2).length === 3);
  }

  // Stopped in the middle, both ways
  const ids = async () => (await rows()).filter((x) => /^many/.test(x[5])).map((x) => x[0]);
  const whole = () => { const there = existsSync(join(pics, 'Sub')) ? readdirSync(join(pics, 'Sub')).filter((n) => !n.includes('.hizou')) : []; return there.every((n) => many[n] && sha(join(pics, 'Sub', n)) === many[n]) ? there.length : -1; };
  if (part('stops')) for (const ms of STOPS) {
    h.invoke('safe_in', { files: await ids(), to: trips, keep: false, forGood: true, password: WORD }).catch(() => {}); await sleep(ms + 600); await h.close();
    h = await launch(data); await enter(); await idle();
    let now = (await rows()).filter((x) => /^many/.test(x[5]) && !x[11]), disk = whole();
    const sealed = now.filter((x) => x[23] === 2).length;
    check(`stopped going in (${ms} ms): every file is in one place or the other`, now.length === 40 && disk >= 0 && disk + sealed >= 40, `${now.length} rows, ${disk} on disk, ${sealed} sealed`);
    await h.invoke('safe_in', { files: await ids(), to: trips, keep: false, forGood: true, password: WORD }); await idle();
    h.invoke('safe_out', { files: await ids(), to: null }).catch(() => {}); await sleep(ms + 300); await h.close();
    h = await launch(data); await enter(); await idle();
    now = (await rows()).filter((x) => /^many/.test(x[5]) && !x[11]); disk = whole(); const still = now.filter((x) => x[23] === 2).length;
    check(`stopped going out (${ms} ms)`, now.length === 40 && disk >= 0 && disk + still >= 40, `${now.length} rows, ${disk} on disk, ${still} sealed`);
    await h.invoke('safe_out', { files: (await rows()).filter((x) => /^many/.test(x[5]) && x[23] === 2).map((x) => x[0]), to: null }).catch(() => {}); await idle();
    check('and all of it back, the same', whole() === 40 && readdirSync(join(pics, 'Sub')).length === 40, readdirSync(join(pics, 'Sub')).length);
  }
  if (part('older')) {
  // An older library, put back by hand, from before Trips was hidden again
  const lib = join(data, 'library.vdb'), beside = join(data, 'vault.list'), away = join(work, 'vault away'), old = join(work, 'older.vdb');
  const trip = async () => (await library()).folders.some((f) => /Trips/.test(f[4])), vaults = async () => (await h.invoke('vault_status')).dirs[0];
  const locked = async () => { await h.until(`document.querySelector('#wl-field')`); await type('#wl-field', WORD); await h.run(`document.querySelector('#wl-field').form.requestSubmit()`); await h.until(`document.querySelector('.hz-side')`, 30000); await h.calm(); };
  // (Something else may just be looking at the folder, like a virus scanner.)
  const move = async (from, to) => { for (let i = 0; ; i++) try { return renameSync(from, to); } catch (e) { if (i > 49) throw e; await sleep(200); } };
  const putBack = () => { for (const x of ['-wal', '-shm']) rmSync(lib + x, { force: true }); copyFileSync(old, lib); };
  await h.invoke('safe_hide', { id: trips, on: false }); await h.invoke('lock'); check('it shows before the backup', await trip());
  await h.close(); h = await launch(data); await enter(); await h.close(); for (const x of ['-wal', '-shm']) if (existsSync(lib + x)) copyFileSync(lib + x, old + x); copyFileSync(lib, old);
  h = await launch(data); await enter(); await h.invoke('safe_hide', { id: trips, on: true }); await h.close();
  check('there is a list beside the library', existsSync(beside));
  await move(vault, away); putBack(); for (const x of ['-wal', '-shm']) if (existsSync(old + x)) copyFileSync(old + x, lib + x);
  h = await launch(data); await locked(); await idle();
  check('an older library, the drive away: it stays hidden, and nothing has to wait', !(await trip()) && !(await vaults()).waits, JSON.stringify(await vaults()));
  await h.close(); rmSync(beside, { force: true }); putBack(); for (const x of ['-wal', '-shm']) if (existsSync(old + x)) copyFileSync(old + x, lib + x);
  h = await launch(data); await locked(); await idle();
  check('without that list it waits, behind the PIN', !(await trip()) && !(await library()).folders.some((f) => f[4].startsWith('<Vault>')) && (await vaults()).waits && !(await vaults()).here, JSON.stringify(await vaults()));
  check('going on takes the PIN', await h.run(`return window.__TAURI_INTERNALS__.invoke('safe_go_on',{id:${(await vaults()).id}}).then(()=>'no',e=>String(e))`).then((e) => e !== 'no' && e));
  await h.invoke('unlock', { pin: '2468' });
  const settings = async () => { await h.reload(`localStorage.setItem('hizou.view','{"t":"settings"}')`); await h.until(`document.querySelector('#vault .hz-wrong')`, 30000); await h.calm(); await h.run(`document.querySelector('#vault').scrollIntoView()`); };
  await settings(); await shot('6-waits'); await button('Go on without it', '#vault'); await h.until(`document.querySelector('.hz-dialog')`); await h.calm(); await shot('7-go-on');
  await button('Go on without it', '.hz-dialog'); await h.until(`!document.querySelector('.hz-dialog')`); await h.calm();
  check('and then it goes on', !(await vaults()).waits && (await trip()), await h.run(`return document.querySelector('#vault .hz-wrong')?.textContent`));
  await h.close(); await move(away, vault); h = await launch(data); await enter(); await idle();
  check('with the drive back every file is there', (await rows()).filter((x) => x[4] === trips && x[23] === 2 && !x[11]).length >= 3, JSON.stringify(await vaults()));
  }
  check('nothing went wrong on the page', !h.errors.length, h.errors.slice(0, 3).join(' | '));
} catch (e) { fails++; console.log('FAIL', e.message); await shot('failed').catch(() => {}); }
await h.close(); console.log(fails ? `${fails} failed` : 'all good'); process.exit(fails ? 1 : 0);
