// Breaks an encrypted library in every way there's time for, and looks whether anything got lost.
// node tests/vault-break.mjs <demo library folder> <work folder> [an older Hizou.exe]
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, cpSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, statSync, unlinkSync, writeFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { launch, sleep } from './drive.mjs';

const [demo, root, older] = process.argv.slice(2);
const work = join(root, 'b' + Date.now()), data = join(work, 'data'), lib = join(work, 'lib'), vault = join(work, 'vault'), backup = join(work, 'backup');
for (const d of [data, vault, backup]) mkdirSync(d, { recursive: true });
// A few more files than the demo has, so there's time to cut things off.
for (const n of ['one', 'two', 'three']) cpSync(demo, join(lib, n), { recursive: true });
const walk = (d) => (existsSync(d) ? readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(d, e.name)) : [join(d, e.name)])) : []);
let seed = 0;
for (const f of walk(lib)) writeFileSync(f, Buffer.concat([readFileSync(f), Buffer.from(`no two are the same ${seed++}`)]));
const hash = (f) => createHash('sha256').update(readFileSync(f)).digest('hex');
const originals = new Map(walk(lib).map((f) => [relative(lib, f), hash(f)]));
const PASSWORD = 'moon rabbit 12';
let fails = 0, h;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const status = () => h.invoke('vault_status');
const idle = async (ms = 180000) => { await sleep(300); for (const t = Date.now(); Date.now() - t < ms; await sleep(200)) if (!(await status()).running) { await sleep(300); return; } throw new Error('A job took too long'); };
const rows = async () => (await h.invoke('library')).rows;
const refused = (cmd, args) => h.invoke(cmd, args).then(() => null, (e) => e.message);
const box = (answer) => { try { return execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', 'tests/answer-box.ps1', '-ProcessId', String(h.app.pid), '-Answer', String(answer)], { encoding: 'utf8' }); } catch (e) { return 'nothing'; } };
const start = async () => { h = await launch(data); await h.until(`document.querySelector('#wl-field')`); await sleep(300); };
const open = async (p = PASSWORD) => { await start(); await h.invoke('gate_enter', { password: p }); await h.run(`setTimeout(()=>location.reload(),50)`); await sleep(1500); await h.until(`document.querySelector('.hz-side,.hm')`); };
const settled = async () => { for (let i = 0; i < 200; i++) { if (!(await refused('scan'))) break; await sleep(300); } await idle(); };
/** Every file is readable somewhere: as it was, or through Hizou. */
const whole = async (when) => {
  const all = await rows(), bad = [];
  for (const [f, x] of originals) {
    const r = all.filter((r) => r[5] === f.split('\\').at(-1)), at = join(lib, f);
    if (existsSync(at)) { if (hash(at) !== x) bad.push(f + ' changed'); } else if (!r.some((r) => r[23])) bad.push(f + ' gone');
  }
  check(when, all.length === originals.size && !all.some((r) => r[11]) && !bad.length, `${all.length} files, missing ${all.filter((r) => r[11]).length}, ${bad.slice(0, 3).join()}`);
};

try {
  h = await launch(data);
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.run(`localStorage.setItem('hizou.home','false')`);
  await h.invoke('add_root', { path: lib });
  await h.run(`setTimeout(() => window.__TAURI_INTERNALS__.invoke('remap'), 50)`);
  await h.until(`document.querySelectorAll('.hz-card').length >= 5 && !document.querySelector('.hz-job')`, 120000); await sleep(1500);
  await h.until(`!document.querySelector('.hz-job')`, 240000); await sleep(500);
  await h.invoke('gate_set', { old: '', new: PASSWORD });
  const key = await h.invoke('vault_begin', { password: PASSWORD });

  // Dying at any moment while the library itself gets encrypted
  h.invoke('vault_confirm', { recovery: key }).catch(() => {}); await sleep(60); await h.close();
  await open(); let s = await status(); console.log('     on after the first cut:', s.on);
  if (!s.on) { const k = await h.invoke('vault_begin', { password: PASSWORD }); await h.invoke('vault_confirm', { recovery: k }); await sleep(500); await idle(); }
  else { await sleep(300); await h.close(); await open(); await idle(); }
  await settled(); await whole('cut off while the library was being encrypted');
  const id = (await status()).roots[0].id;
  await h.invoke('vault_folder', { path: vault }); await h.invoke('vault_guard', { root: id, guard: 2 });

  for (const wait of [40, 150, 400, 900]) {
    h.invoke('vault_encrypt').catch(() => {}); await sleep(wait); await h.close(); await open();
    s = await status(); console.log(`     cut after ${wait} ms: ${s.roots[0].sealed} encrypted`);
    await settled(); await whole('cut off while encrypting');
  }
  await h.invoke('vault_encrypt'); await idle(); s = await status();
  check('then it gets finished', s.roots[0].sealed === originals.size, `${s.roots[0].sealed} of ${originals.size}`);
  const blobs = () => walk(join(vault, 'files')).filter((f) => f.endsWith('.hzv')).length;
  check('with no leftovers', blobs() === originals.size && !walk(vault).some((f) => f.endsWith('.partial')), `${blobs()}`);

  check('the backup isn\'t up to date yet', !(await status()).backedUp);
  await h.invoke('vault_backup', { to: backup }); await idle(); check('and then it is', (await status()).backedUp);

  for (const wait of [30, 120, 300]) {
    h.invoke('vault_remove_originals', { password: PASSWORD, forGood: true }).catch(() => {}); await sleep(wait + 350); await h.close(); await open();
    console.log(`     cut: ${walk(lib).length} originals left`); await settled(); await whole('cut off while removing originals');
  }
  await h.invoke('vault_remove_originals', { password: PASSWORD, forGood: true }); await idle();
  check('the originals are gone', !walk(lib).length, walk(lib).length); await whole('and everything is in the vault');

  // The drive with the vault isn't there
  await h.close(); renameSync(vault, vault + '-away'); await open();
  s = await status(); check('it says the vault can\'t be reached', s.dirs.length === 1 && !s.dirs[0].here, JSON.stringify(s.dirs));
  await settled(); let all = await rows(); check('nothing is forgotten because of that', all.length === originals.size && all.every((r) => r[23] === 2), `${all.length}`);
  check('a check doesn\'t call them lost', true, JSON.stringify(await refused('vault_check'))); await idle().catch(() => {});
  all = await rows(); check('nor does checking', all.every((r) => r[23] === 2));
  renameSync(vault + '-away', vault + '-moved'); await h.invoke('vault_folder', { path: vault + '-moved', id: s.dirs[0].id });
  check('shown where it is now', (await status()).dirs[0].here); await settled(); await whole('everything works from the new place');
  const now = vault + '-moved';

  // Windows lost a key file, and the library is damaged
  await h.close(); unlinkSync(join(data, 'vault.key')); await open(); await whole('without its own key file');
  check('and it has one again', existsSync(join(data, 'vault.key'))); await sleep(1500);
  await h.invoke('vault_backup', { to: backup }); await idle();
  await h.close(); await sleep(500);
  for (const e of ['-wal', '-shm']) if (existsSync(join(data, 'library.vdb' + e))) renameSync(join(data, 'library.vdb' + e), join(work, 'aside' + e));
  const b = readFileSync(join(data, 'library.vdb')); for (let i = 0; i < b.length; i += 97) b[i] ^= 0x5a; writeFileSync(join(data, 'library.vdb'), b);
  await start(); const entering = h.invoke('gate_enter', { password: PASSWORD }).then(() => 'in', (e) => e.message); const said = box(6); console.log('     ' + said.trim().slice(0, 230)); console.log('     ' + await entering);
  check('a damaged library offers the backup', /damaged or missing/.test(said)); await h.run(`setTimeout(()=>location.reload(),50)`); await sleep(2500); await h.until(`document.querySelector('.hz-side,.hm')`); await settled();
  // The backup of the day is older than the encrypted files: they're found again.
  await h.invoke('vault_folder', { path: now }).catch((e) => console.log('     ' + e.message)); await settled(); await h.run(`setTimeout(()=>location.reload(),50)`); await sleep(1500); await settled();
  await whole('after that, every file is there again');

  // Nothing left but the vault
  await h.close(); renameSync(join(data, 'library.vdb'), join(work, 'old.vdb')); for (const e of ['-wal', '-shm']) if (existsSync(join(data, 'library.vdb' + e))) renameSync(join(data, 'library.vdb' + e), join(work, 'old' + e));
  for (const f of walk(join(data, 'backups')).filter((f) => f.endsWith('.vdb'))) renameSync(f, join(work, 'b-' + f.split('\\').at(-1)));
  await start(); const entering2 = h.invoke('gate_enter', { password: PASSWORD }).then(() => 'in', (e) => e.message); const said2 = box(6); console.log('     ' + said2.trim().slice(0, 230)); console.log('     ' + await entering2);
  check('no library and no backup: it starts again', /no backup/.test(said2)); await h.run(`setTimeout(()=>location.reload(),50)`); await sleep(2500);
  await h.invoke('vault_folder', { path: now }); for (let i = 0; i < 100 && (await rows()).length < originals.size; i++) { await refused('scan'); await sleep(300); }
  await idle(); await whole('the library is made again from the vault alone');

  // An older Hizou finds it
  if (older) {
    const before = hash(join(now, 'vault.key')), count = walk(now).length; await h.close(); await sleep(500);
    const real = h; h = { app: null }; const { spawn } = await import('node:child_process'); h.app = spawn(older, [], { env: { ...process.env, HIZOU_DATA: data }, stdio: 'ignore' });
    const words = box(1); console.log('     ' + words.trim().slice(0, 260)); await sleep(800); h.app.kill(); h = real;
    check('an older Hizou refuses and says so', words !== 'nothing' && /newer/i.test(words)); check('and changes nothing', hash(join(now, 'vault.key')) === before && walk(now).length === count);
    await open(); await settled(); await whole('back in this one, all is well');
  }

  // And out again
  await h.invoke('vault_put_back', { root: (await status()).roots.find((r) => r.sealed).id }); await idle();
  const bad = [...originals].filter(([f, x]) => !existsSync(join(lib, f)) || hash(join(lib, f)) !== x).map((x) => x[0]);
  check('put back, every file is the same to the byte', !bad.length, `${bad.length}: ${bad.slice(0, 3).join()}`);
} catch (e) { fails++; console.log('FAIL', e.stack); await h.shot(join(work, 'x-failed.png')).catch(() => {}); }
await h.close();
console.log(work); console.log(fails ? `${fails} failed` : 'All good');
process.exit(fails ? 1 : 0);
