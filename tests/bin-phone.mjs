// Deleting and the Bin on the phone, with made-up files in "Hizou test photos/Round A". Run as
//   node tests/bin-phone.mjs <folder with the phone helpers pd.mjs and own2.mjs>
// "Hizou test" has to be allowed to see files first. It's force-stopped in the middle of the jobs.
import { pathToFileURL } from 'node:url';
import { join } from 'node:path';
const at = (f) => import(pathToFileURL(join(process.argv[2], f)));
const { ready, open, job, look, sums, ok, end, T, V, PW, sleep, adb, stop } = await at('own2.mjs');
const D = T + '/Round A', OTHER = T + '/Trip/notes.txt';
// Samsung's phones keep what's in the bin in a folder of its own. Others leave it where it was, hidden.
const STORE = D.replace('/storage/emulated/0/', '/storage/emulated/0/.trash-storage/');
const both = () => { let s = {}; try { s = sums(STORE); } catch { /* not a Samsung */ } return { ...s, ...sums(D) }; };
const base = (o) => Object.fromEntries(Object.entries(o).map(([f, h]) => [f.replace(/\.trashed-\d+-/, ''), h]));
const same = (a, b) => JSON.stringify(Object.entries(a).sort()) === JSON.stringify(Object.entries(b).sort());
/** What anybody sees in the folder. Not Samsung: the original of an encrypted file stays there, hidden, until the bin lets it go. */
const readable = () => Object.fromEntries(Object.entries(sums(D)).filter(([f]) => !f.includes('.trashed-')));
const hidden = () => Object.keys(both()).filter((f) => f.includes('.trashed-')).length;
await ready?.(); console.log('the phone is ready');
let p = await open(); const st = await p.invoke('phone_start');
if (!st.access) { console.log('Hizou test may not see files yet'); process.exit(2); }
if (!(await p.invoke('phone_own')).folders.some((f) => f.path === D)) await p.invoke('phone_add', { paths: [D] });
// Other tests leave folders of their own. Everything here is counted, so only this one stays in the library.
for (const f of (await p.invoke('phone_own')).folders.filter((f) => f.path !== D && f.path.startsWith(T + '/'))) await p.invoke('phone_remove', { id: f.id });
await look(p);
const rows = async () => (await p.invoke('library')).rows, live = async () => (await rows()).filter((r) => !r[11]);
// Other tests may have left something in the Bin: only what comes from this folder counts.
const bin = async () => (await p.invoke('bin_list')).all.filter((x) => !x.place || x.place === D || x.place.startsWith(D + '/'));
// An earlier run that stopped half way left the folder encrypted
{ const v = await p.invoke('vault_status'), x = v.roots.find((r) => r.path === D); if (x && (x.guard || x.sealed)) { const l = await bin(); if (l.length) await p.invoke('bin_restore', { keys: l.map((b) => b.key) }); await job(p, 'vault_put_back', { root: x.id }, 200000); await p.invoke('vault_guard', { root: x.id, guard: 0 }); await look(p); } }
// What an earlier run left in the bin
const left = await bin(); if (left.length) { await p.invoke('bin_restore', { keys: left.map((x) => x.key) }); await look(p); }
// Samsung's bin doesn't give a name like this one back by itself.
adb('shell', `cd "${D}/Sketchbook" && { [ -e "Ferry (1).png" ] || cp -p Ferry.png "Ferry (1).png"; }`); await look(p);
const before = both(), all = await live(); console.log(Object.keys(before).length, 'files,', all.length, 'in the library, Android bin:', st.bin);
ok('every file is in the library', all.length === Object.keys(before).length);
const id = (n) => all.find((r) => r[5] === n)[0];
const again = async () => { p.close(); stop(); await sleep(900); p = await open(); await look(p); };

// Ordinary files
let d = await p.invoke('phone_delete', { files: [id('Moth.jpg'), id('Waves.mp4'), id('Fox.png')] });
ok('three deleted', d.done === 3 && !d.failed, JSON.stringify(d));
ok('they are in the phone\'s bin, whole', hidden() === 3 && same(base(both()), before), hidden());
let b = await bin(); ok('the Bin lists them', b.length === 3 && b.every((x) => x.android === st.bin && x.until > Date.now() + 29 * 864e5), JSON.stringify(b));
await look(p); ok('looking again keeps them there', (await bin()).length === 3 && (await live()).length === all.length - 3);
ok('a picture in the Bin opens', await p.run(`return (await window.__TAURI_INTERNALS__.invoke('bin_picture',{key:${JSON.stringify(b.find((x) => x.name === 'Moth.jpg').key)},longest:400})).byteLength>1000`));
d = await p.invoke('bin_restore', { keys: b.filter((x) => x.name !== 'Fox.png').map((x) => x.key) }); ok('two restored', d.done === 2 && !d.failed, JSON.stringify(d)); await look(p);
let now = await rows(); ok('with their old number, so with their history', ['Moth.jpg', 'Waves.mp4'].every((n) => now.find((r) => r[0] === id(n) && r[5] === n && !r[11])));
// Another file took the name
adb('shell', `cp "${D}/Sketchbook/Teacup.png" "${D}/Sketchbook/Fox.png"`); const tea = both()['./Sketchbook/Fox.png'];
d = await p.invoke('bin_restore', { keys: (await bin()).map((x) => x.key) }); let s = both();
ok('a new file with the same name is not replaced', s['./Sketchbook/Fox.png'] === tea && Object.values(s).includes(before['./Sketchbook/Fox.png']), JSON.stringify(d) + Object.keys(s).filter((f) => /Fox/.test(f)));
const extra = Object.entries(s).find(([f, h]) => /Fox/.test(f) && h === before['./Sketchbook/Fox.png'])[0];
adb('shell', `mv "${D}/${extra.slice(2)}" "${D}/Sketchbook/Fox.png"`); await look(p); ok('back to the start', same(both(), before), Object.keys(both()).join());
// Stopped in the middle
const ids = (await live()).map((r) => r[0]);
for (const ms of [30, 120, 300, 700]) {
  p.invoke('phone_delete', { files: ids }).catch(() => {}); await sleep(ms); await again();
  s = both(); ok(`stopped after ${ms} ms: every file is there or in the bin`, same(base(s), before), Object.keys(s).length);
  b = await bin(); const n = hidden(); ok('the Bin and the library agree with the folder', b.length === n && (await live()).length === ids.length - n, `${b.length} ${n} ${(await live()).length}`);
  p.invoke('bin_restore', { keys: b.map((x) => x.key) }).catch(() => {}); await sleep(ms); await again();
  ok('stopped while restoring too', same(base(both()), before));
  const rest = await bin(); d = await p.invoke('bin_restore', { keys: rest.map((x) => x.key) }); await look(p); { const t = both(), l = (await live()).length; ok('and all of it back', same(t, before) && l === ids.length, JSON.stringify({ d, rest: rest.map((x) => [x.name, x.key]), l, odd: [...Object.keys(t).filter((f) => t[f] !== before[f]), '/', ...Object.keys(before).filter((f) => !t[f])] })); }
}

// Encrypted, only in Hizou
if (!(await p.invoke('vault_status')).on) { const k = await p.invoke('vault_begin', { password: PW }); await p.invoke('vault_confirm', { recovery: k }); await sleep(3000); p.close(); p = await open(); }
if (!(await p.invoke('vault_status')).dirs.length) await p.invoke('phone_vault', { place: '/storage/emulated/0' });
const f = (await p.invoke('phone_own')).folders.find((x) => x.path === D);
await p.invoke('vault_guard', { root: f.id, guard: 2 }); await job(p, 'vault_encrypt', {}, 200000);
// Both an original and a copy: they go and come together.
d = await p.invoke('phone_delete', { files: [id('Moth.jpg')] }); b = await bin();
ok('an original and its copy are one thing in the Bin', d.done === 1 && b.length === 1 && b[0].name === 'Moth.jpg', JSON.stringify(b.map((x) => [x.name, x.key[0]])));
d = await p.invoke('bin_restore', { keys: [b[0].key] }); await look(p); now = await rows(); const seen = readable();
ok('in a folder only Hizou keeps, the encrypted one comes back and no ordinary one', d.done === 1 && !Object.keys(seen).some((x) => x.endsWith('/Moth.jpg')) && Object.keys(seen).length === Object.keys(before).length - 1 && now.find((r) => r[0] === id('Moth.jpg'))[23] === 2 && !(await bin()).length, JSON.stringify(d));
let r = await job(p, 'vault_remove_originals', { password: PW, forGood: true, roots: [f.id] }, 200000); ok('now they are only in Hizou', !Object.keys(readable()).length && (await live()).every((x) => x[23] === 2), JSON.stringify(r));
d = await p.invoke('phone_delete', { files: [id('Ferry.png'), id('Waves.mp4'), id('Tower.png')] }); b = await bin();
ok('encrypted ones wait in Hizou', d.done === 3 && b.length === 3 && b.every((x) => !x.android) && !Object.keys(readable()).length, JSON.stringify(d));
d = await p.invoke('bin_delete', { keys: [b.find((x) => x.name === 'Tower.png').key] }); ok('one deleted for good, and only that one', d.done === 1 && (await bin()).length === 2);
await p.invoke('bin_restore', { keys: (await bin()).map((x) => x.key) }); ok('the others are back', (await live()).length === ids.length - 1);
const rest = (await live()).map((x) => x[0]);
for (const ms of [20, 80, 200]) {
  p.invoke('phone_delete', { files: rest }).catch(() => {}); await sleep(ms); await again();
  const n = (await live()).length, m = (await bin()).length; ok(`encrypted, stopped after ${ms} ms: nothing is lost`, n + m === rest.length, `${n} + ${m} of ${rest.length}`);
  await p.invoke('bin_restore', { keys: (await bin()).map((x) => x.key) }); ok('and all of it back', (await live()).length === rest.length);
}
// Out of the vault again: the same files, to the byte.
r = await job(p, 'vault_put_back', { root: f.id }, 200000); const want = { ...before }; delete want['./Sketchbook/Tower.png'];
ok('everything is the same to the byte', same(readable(), want), JSON.stringify(r) + Object.keys(readable()).length);
await p.invoke('vault_guard', { root: f.id, guard: 0 }).catch(() => {});
// Only made-up files are in there.
if ((await bin()).length) { d = await p.invoke('bin_delete', { keys: (await bin()).map((x) => x.key) }); ok('the Bin is empty at the end', !d.failed && !(await bin()).length, JSON.stringify(d)); }
console.log(p.errors.filter((e) => !/Failed to load/.test(e)).slice(0, 5)); p.close();
// The one deleted for good is put there again for the next run.
adb('push', join(process.argv[2], 'Tower.png'), `${D}/Sketchbook/Tower.png`); end();
