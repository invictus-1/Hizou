// The vault's own folders on the phone, with made-up files in "Hizou test photos/Round A". Run as
//   node tests/store-phone.mjs <folder with the phone helpers pd.mjs and own2.mjs>
// "Hizou test" is force-stopped in the middle of the jobs. What's deleted for good are its made-up files.
import { pathToFileURL } from 'node:url';
import { join } from 'node:path';
const { ready, open, job, look, sums, ok, end, T, V, PW, sleep, adb, stop } = await import(pathToFileURL(join(process.argv[2], 'own2.mjs')));
const D = T + '/Round A', STORE = D.replace('/storage/emulated/0/', '/storage/emulated/0/.trash-storage/');
const clean = (o) => Object.fromEntries(Object.entries(o).map(([f, h]) => [f.replace(/\.trashed-\d+-/, ''), h]));
const binned = () => { let s = {}; try { s = sums(STORE); } catch { /* not a Samsung */ } return clean({ ...s, ...Object.fromEntries(Object.entries(sums(D)).filter(([f]) => f.includes('.trashed-'))) }); };
const plain = () => Object.fromEntries(Object.entries(sums(D)).filter(([f]) => !f.includes('.trashed-')));
const same = (a, b) => JSON.stringify(Object.entries(a).sort()) === JSON.stringify(Object.entries(b).sort());
await ready?.(); console.log('the phone is ready');
let p = await open(); const st = await p.invoke('phone_start');
if (!st.access) { console.log('Hizou test may not see files yet'); process.exit(2); }
if (!(await p.invoke('phone_own')).folders.some((f) => f.path === D)) await p.invoke('phone_add', { paths: [D] });
if (!(await p.invoke('vault_status')).on) { const k = await p.invoke('vault_begin', { password: PW }); await p.invoke('vault_confirm', { recovery: k }); await sleep(3000); p.close(); p = await open(); }
if (!(await p.invoke('vault_status')).dirs.some((d) => d.now)) await p.invoke('phone_vault', { place: '/storage/emulated/0' });
const lib = () => p.invoke('library'), live = async () => (await lib()).rows.filter((r) => !r[11]);
const idle = async () => { await sleep(300); for (let i = 0; i < 1500 && (await p.invoke('vault_status')).running; i++) await sleep(200); await sleep(300); };
const again = async () => { p.close(); stop(); await sleep(900); p = await open(); await idle(); };
const at = async (path) => (await lib()).folders.find((f) => f[4] === path)?.[0];
const inside = async () => { const l = await lib(), own = new Set(l.folders.filter((f) => f[4].startsWith('/<Vault>')).map((f) => f[0])); return l.rows.filter((r) => own.has(r[4]) && !r[11]); };
const outside = async () => { const l = await lib(), own = new Set(l.folders.filter((f) => f[4].startsWith(D)).map((f) => f[0])); return l.rows.filter((r) => own.has(r[4]) && !r[11]); };
// What an earlier run left
{ const l = await p.invoke('bin_list'); if (l.all.length) await p.invoke('bin_restore', { keys: l.all.map((b) => b.key) }); const i = await inside(); if (i.length) await job(p, 'safe_out', { files: i.map((r) => r[0]), to: null }, 200000); }
await look(p);
const before = plain(), start = await outside(), n = start.length, ids = start.map((r) => r[0]);
ok('every file is in the library', n === Object.keys(before).length && n > 5, n + ' ' + Object.keys(before).length);
const name = (x) => start.find((r) => r[0] === x)[5];

// Folders
const trips = (await at('/<Vault>/Trips')) ?? await p.invoke('safe_make', { up: null, name: 'Trips' });
const day = (await at('/<Vault>/Trips/Day one')) ?? await p.invoke('safe_make', { up: trips, name: 'Day one' });
ok('a folder in a folder', await at('/<Vault>/Trips/Day one') === day);

// A copy
let r = await job(p, 'safe_in', { files: ids.slice(0, 2), to: trips, keep: true, forGood: false, password: null }, 200000);
ok('copied, with the originals kept', (await inside()).length === 2 && same(plain(), before) && (await outside()).length === n, JSON.stringify(r));
await job(p, 'safe_out', { files: (await inside()).map((x) => x[0]), to: null }, 200000); await look(p);
ok('and the copies out again: nothing is replaced', Object.entries(before).every(([f, h]) => plain()[f] === h), Object.keys(plain()).length);
// The copies came out beside the originals, under another name
{ const extra = Object.keys(plain()).filter((f) => !before[f]); for (const f of extra) adb('shell', `rm "${D}/${f.slice(2)}"`); await look(p); ok('back to the start', same(plain(), before) && (await outside()).length === n, extra.join()); }

// To Android's bin
const two = (await outside()).slice(0, 2).map((x) => [x[0], x[5]]);
r = await job(p, 'safe_in', { files: two.map((x) => x[0]), to: day, keep: false, forGood: false, password: null }, 200000);
ok('moved in, with the originals in the bin', (await inside()).length === 2 && Object.keys(plain()).length === n - 2 && two.every(([, f]) => Object.keys(binned()).some((b) => b.endsWith('/' + f))), JSON.stringify(r));
ok('they keep their number, so their history', (await inside()).every((x) => two.some(([id]) => id === x[0])));
r = await job(p, 'safe_out', { files: two.map((x) => x[0]), to: null }, 200000); await look(p);
ok('out again, the same to the byte', same(plain(), before), JSON.stringify(r) + Object.keys(plain()).length);
if ((await p.invoke('bin_list')).all.length) await p.invoke('bin_delete', { keys: (await p.invoke('bin_list')).all.map((b) => b.key) });

// A wrong password
ok('deleting for good needs the password', await p.invoke('safe_in', { files: ids, to: trips, keep: false, forGood: true, password: 'no' }).then(() => false, () => true) && same(plain(), before));

// Stopped in the middle, every way
for (const way of ['good', 'bin']) for (const ms of [40, 150, 400, 900]) {
  p.invoke('safe_in', { files: (await outside()).map((x) => x[0]), to: trips, keep: false, forGood: way === 'good', password: way === 'good' ? PW : null }).catch(() => {}); await sleep(ms); await again(); await look(p);
  let o = plain(), i = await inside(), b = way === 'bin' ? binned() : {};
  const names = new Set([...Object.keys(o).map((f) => f.split('/').pop()), ...i.map((x) => x[5])]);
  ok(`${way}, stopped after ${ms} ms: every file is there`, names.size === new Set(Object.keys(before).map((f) => f.split('/').pop())).size && Object.entries(o).every(([f, h]) => before[f] === h), `${Object.keys(o).length} out, ${i.length} in, ${Object.keys(b).length} in the bin`);
  await job(p, 'safe_in', { files: (await outside()).map((x) => x[0]), to: trips, keep: false, forGood: true, password: PW }, 200000).catch(() => {}); await look(p);
  i = await inside(); ok('the rest goes in too', i.length === n && !(await outside()).length && !Object.keys(plain()).length, `${i.length} ${Object.keys(plain()).length}`);
  p.invoke('safe_out', { files: i.map((x) => x[0]), to: null }).catch(() => {}); await sleep(ms); await again(); await look(p);
  i = await inside(); if (i.length) await job(p, 'safe_out', { files: i.map((x) => x[0]), to: null }, 200000); await look(p);
  ok('and out again, stopped once: the same to the byte', same(plain(), before) && !(await inside()).length && (await outside()).length === n, `${Object.keys(plain()).length} ${(await inside()).length} ${(await outside()).length}`);
  const left = (await p.invoke('bin_list')).all; if (left.length) await p.invoke('bin_delete', { keys: left.map((x) => x.key) });
}

// Hidden with the PIN
await job(p, 'safe_in', { files: ids.slice(0, 1), to: day, keep: false, forGood: true, password: PW }, 200000).catch(() => {});
let l = await lib(); const had = l.hasPin; if (!had) await p.invoke('set_pin', { old: '', new: '2468' });
await p.invoke('safe_hide', { id: day, on: true }); await p.invoke('lock'); l = await lib();
ok('a hidden folder and its file are out of sight', l.locked && !l.folders.some((f) => f[4].includes('Day one')) && !l.rows.some((x) => x[0] === (ids[0])), name(ids[0]));
await p.invoke('unlock', { pin: '2468' }); l = await lib(); ok('with the PIN they show', l.folders.some((f) => f[4].includes('Day one')) && l.rows.some((x) => x[5] === name(ids[0])));
await again(); l = await lib(); ok('after a restart they are hidden again', l.locked && !l.folders.some((f) => f[4].includes('Day one')));
// Moved in with the original in Android's bin, and then deleted in there
await p.invoke('unlock', { pin: '2468' });
{ const x = (await outside())[0], bin = async () => (await p.invoke('bin_list')).all;
  await job(p, 'safe_in', { files: [x[0]], to: day, keep: false, forGood: false, password: null }, 200000); await p.invoke('phone_delete', { files: [x[0]] }); await sleep(500);
  const open = (await bin()).length; await p.invoke('lock'); const shut = await bin();
  ok('deleted in a hidden folder: neither it nor its original shows in the Bin', open > 0 && !shut.some((b) => b.name === x[5]), `${open} with the PIN, ${shut.length} without`);
  await p.invoke('unlock', { pin: '2468' }); const b = await bin(); await p.invoke('bin_restore', { keys: b.filter((y) => y.key.startsWith('v:')).map((y) => y.key) });
  const rest = await bin(); if (rest.length) await p.invoke('bin_delete', { keys: rest.map((y) => y.key) });
  ok('and it comes back', (await inside()).some((y) => y[5] === x[5])); }
await p.invoke('unlock', { pin: '2468' }); await p.invoke('safe_hide', { id: await at('/<Vault>/Trips/Day one'), on: false }); if (!had) await p.invoke('set_pin', { old: '2468', new: '' });
await job(p, 'safe_out', { files: (await inside()).map((x) => x[0]), to: null }, 200000); await look(p);
ok('everything is as it was', same(plain(), before) && (await outside()).length === n);
await p.invoke('safe_remove', { id: await at('/<Vault>/Trips/Day one') }); await p.invoke('safe_remove', { id: await at('/<Vault>/Trips') }); ok('the folders are gone', !(await at('/<Vault>/Trips')));
console.log(p.errors.filter((e) => !/Failed to load/.test(e)).slice(0, 5), V); p.close(); end();
