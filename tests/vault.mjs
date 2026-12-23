// Maximum security from start to finish, on copies of a demo library: node tests/vault.mjs <demo library folder> <work folder> [on | back]
// on: turning it on, encrypting, looking and playing, and what a closed one gives away. back: opening it again, the check,
// the backup, the rescue, and turning it off. Without a name all of it, one after the other.
// The work folder gets a new folder of its own every time.
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, cpSync, existsSync, mkdirSync, openSync, readdirSync, readFileSync, readSync, closeSync, statSync, writeFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { launch, sleep, soon } from './drive.mjs';

const [demo, root, only] = process.argv.slice(2), part = (p) => !only || only === p;
const work = join(root, 'v' + Date.now()), data = join(work, 'data'), lib = join(work, 'lib'), vault = join(work, 'vault'), saved = join(work, 'saved'), backup = join(work, 'backup'), out = join(work, 'rescued');
for (const d of [data, vault, saved, backup, out]) mkdirSync(d, { recursive: true });
cpSync(demo, lib, { recursive: true, filter: () => true }); // (without the filter, Node stops without a word on folders with Japanese names)
writeFileSync(join(lib, 'Clips', 'Waves.srt'), '1\n00:00:00,500 --> 00:00:30,000\nA line of subtitles\n');
// What the setup does: the rescue program lies beside Hizou.
if (existsSync('src-tauri/target/release/hizou-rescue.exe')) copyFileSync('src-tauri/target/release/hizou-rescue.exe', 'src-tauri/target/release/Hizou Rescue.exe');

let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; return ok; };
const walk = (d) => (existsSync(d) ? readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(d, e.name)) : [join(d, e.name)])) : []);
const hash = (f) => createHash('sha256').update(readFileSync(f)).digest('hex');
const originals = new Map(walk(lib).map((f) => [relative(lib, f), hash(f)]));
const media = [...originals.keys()].filter((f) => !f.endsWith('.srt'));
/** Anything readable: names, databases, pictures and videos. */
const words = ['SQLite format 3', 'Coast drive', 'Sketchbook', 'Night market', 'Lantern', 'ftypisom', 'JFIF', 'IHDR', 'moon rabbit'];
const wide = words.map((w) => [w, Buffer.from(w), Buffer.from(w, 'utf16le')]);
const readable = (dir, skip = () => false) => walk(dir).filter((f) => !skip(f)).flatMap((f) => {
  let b; try { b = readFileSync(f); } catch { return [f + ': could not be read']; }
  return wide.filter(([, a, u]) => b.includes(a) || b.includes(u)).map(([w]) => `${relative(work, f)}: ${w}`);
});
const PASSWORD = 'moon rabbit 12';

let h = await launch(data);
const fill = (label, v) => h.run(`const i=document.querySelector('[aria-label="${label}"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(i,${JSON.stringify(v)}); i.dispatchEvent(new Event('input',{bubbles:true}))`);
const button = (text) => h.run(`const b=[...document.querySelectorAll('button')].find(b=>b.textContent.startsWith(${JSON.stringify(text)})); if(!b||b.disabled) return false; b.click(); return true`);
const page = async (t) => { await h.reload(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view',${JSON.stringify(JSON.stringify({ t }))})`); await h.until(`document.querySelector('.hz-side')&&!document.querySelector('.wg')`); await h.calm(); };
const status = () => h.invoke('vault_status');
const idle = async (ms = 120000) => { if (!(await soon(async () => !(await h.invoke('vault_status')).running, ms))) throw new Error('A job took too long'); await h.calm(); };
const rows = () => h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).rows`);
const refused = (cmd, args) => h.invoke(cmd, args).then(() => null, (e) => e.message);
const enter = async (p = PASSWORD) => { await h.until(`document.querySelector('#wl-field')`); await h.calm(); for (let i = 0; i < 5 && (await h.run(`const f=document.querySelector('#wl-field'); f.focus(); f.select(); return f.value`)) !== p; i++) await h.send('Input.insertText', { text: p }); /* (again if somebody's own typing landed in it) */ await h.key('Enter', 'Enter', 13); await h.send('Input.dispatchKeyEvent', { type: 'char', text: '\r', key: 'Enter', windowsVirtualKeyCode: 13 }); await h.calm(); };
const inside = async () => { await h.until(`!document.querySelector('.wg')&&document.querySelector('.hz-side,.hm')`, 30000); await h.calm(); };
const pictures = (sel = '.hz-body img') => h.run(`const l=[...document.querySelectorAll('${sel}')]; await Promise.all(l.map(i=>i.complete||new Promise(r=>{i.onload=i.onerror=r;setTimeout(r,5000)}))); return {all:l.length,broken:l.filter(i=>!i.naturalWidth).map(i=>i.src),from:[...new Set(l.map(i=>new URL(i.src).origin))]}`);
const toast = () => h.run(`return document.querySelector('.hz-toast')?.textContent ?? ''`);
const shot = (n) => h.shot(join(work, n + '.png'));

try {
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.invoke('add_root', { path: lib });
  await h.remap(`localStorage.setItem('hizou.home','false')`);
  await h.until(`document.querySelectorAll('.hz-card').length >= 5`);
  await h.until(`!document.querySelector('.hz-job') && document.querySelectorAll('.hz-card img').length >= 5`, 240000); // (making previews lets everything else go first)
  await h.calm();
  const before = await rows();
  check('the library is in', before.length === media.length, before.length);
  const one = (n) => before.find((r) => r[5] === n);
  await h.invoke('set_favorite', { item: one('Fox.png')[1], on: true });
  await h.invoke('tag_items', { items: [one('Fox.png')[1]], name: 'redhead', on: true });

  let key, s, p, left, now, foxy, id = one('Waves.mp4')[0];
  const web = (f) => /EBWebView/i.test(f), note = (f) => web(f) || f === join(data, 'library.db'), exe = (f) => f.endsWith('.exe');
  if (part('on')) {
  // Turning it on
  await page('settings');
  check('a password comes first', /Set a password on the gates first/.test(await h.run(`return document.querySelector('#vault').textContent`)));
  check('and without one it is refused', !!(await refused('vault_begin', { password: '' })));
  await h.invoke('gate_set', { old: '', new: 'short1' });
  check('a short password is refused', /10/.test(await refused('vault_begin', { password: 'short1' })), await refused('vault_begin', { password: 'short1' }));
  await h.invoke('gate_set', { old: 'short1', new: PASSWORD });
  await page('settings'); await h.run(`document.querySelector('#vault').scrollIntoView()`); await shot('1-off');
  check('the button opens the first step', await button('Turn on encryption')); await h.calm();
  await fill('Your password', 'not it at all'); await button('Go on'); await h.until(`document.querySelector('.hz-dialog .hz-wrong')`);
  await fill('Your password', PASSWORD); await button('Go on'); await h.until(`document.querySelector('.hz-recovery')`, 30000); await h.calm(); await shot('2-key');
  key = await h.run(`return document.querySelector('.hz-recovery').textContent`);
  check('nothing is encrypted yet', existsSync(join(data, 'library.db')) && !existsSync(join(data, 'library.vdb')));
  await button("I've kept it safe"); await h.calm();
  await fill('Recovery key', 'AAAA-BBBB-CCCC-DDDD-EEEE-FFFF'); await h.until(`[...document.querySelectorAll('.hz-dialog button')].some(b=>b.textContent==='Turn on encryption'&&!b.disabled)`);
  await h.run(`[...document.querySelectorAll('.hz-dialog button')].find(b=>b.textContent==='Turn on encryption').click()`); await h.until(`document.querySelector('.hz-dialog .hz-wrong')`, 30000); await shot('3-typed-wrong');
  await fill('Recovery key', key.toLowerCase().replaceAll('-', ' ')); await sleep(100);
  await h.run(`[...document.querySelectorAll('.hz-dialog button')].find(b=>b.textContent==='Turn on encryption').click()`);
  await h.until(`!document.querySelector('.hz-dialog')&&/Encryption is on/.test(document.querySelector('#vault')?.textContent??'')`, 60000); await idle();
  check('the library is encrypted now', existsSync(join(data, 'library.vdb')) && statSync(join(data, 'library.db')).size <= 4096); // a note to older versions of Hizou, with nothing in it
  check('nothing in Hizou\'s folder can be read', !readable(data, note).length, readable(data, note).slice(0, 6).join(' | '));
  foxy = (await rows()).find((r) => r[5] === 'Fox.png');
  check('history came along', (await rows()).length === before.length && foxy[18] === 1 && foxy[10] === one('Fox.png')[10]);
  await page('images'); p = await pictures();
  check('covers show from the vault', p.all > 5 && !p.broken.length && p.from.join() === 'http://vault.localhost', JSON.stringify(p).slice(0, 200));

  // Choosing a folder and encrypting
  await page('settings');
  check('encrypting needs a folder', /folder/i.test(await refused('vault_encrypt') ?? (await idle(), (await toast()))));
  check('not inside the library', !!(await refused('vault_folder', { path: join(lib, 'Clips') })), await refused('vault_folder', { path: join(lib, 'Clips') }));
  await h.invoke('vault_folder', { path: vault });
  await page('settings'); await h.run(`document.querySelector('#vault').scrollIntoView()`); await shot('4-folders');
  await h.run(`const s=document.querySelector('.hz-vault select'); Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype,'value').set.call(s,'1'); s.dispatchEvent(new Event('change',{bubbles:true}))`); await h.calm();
  check('begin encrypting', await button('Begin encrypting')); await h.calm(); await shot('5-encrypting');
  await idle(); await h.calm(); console.log('     ' + await toast());
  s = await status();
  check('every file has a copy', s.roots[0].sealed === media.length && s.roots[0].originals === media.length, JSON.stringify(s.roots[0]));
  check('the originals are untouched', [...originals].every(([f, x]) => hash(join(lib, f)) === x));
  check('nothing in the vault can be read', !readable(vault, exe).length, readable(vault, exe).slice(0, 6).join(' | '));
  check('the rescue program is with it', existsSync(join(vault, 'Hizou Rescue.exe')) && existsSync(join(vault, 'vault.key')));
  check('the folder can\'t be taken out now', /Put it back/.test(await refused('remove_root', { id: s.roots[0].id }) ?? ''));

  // Removing the originals. One was changed since: that one has to stay.
  writeFileSync(join(lib, 'Sketchbook', 'Teacup.png'), Buffer.concat([readFileSync(join(lib, 'Sketchbook', 'Teacup.png')), Buffer.from('edited')]));
  await h.invoke('vault_guard', { root: s.roots[0].id, guard: 2 });
  check('a wrong password removes nothing', !!(await refused('vault_remove_originals', { password: 'wrong password', forGood: true })));
  await page('settings'); await h.run(`document.querySelector('#vault').scrollIntoView()`); check('remove originals', await button('Remove ')); await h.calm(); await shot('6-remove');
  await h.run(`document.querySelectorAll('.hz-dialog input[type=radio]')[1].click()`); await sleep(100); await fill('Your password', PASSWORD); await sleep(100);
  await h.run(`document.querySelector('.hz-dialog .gz-btn-danger').click()`); await idle(); await h.calm(); await shot('7-removed'); console.log('     ' + await toast());
  left = walk(lib).map((f) => relative(lib, f)).sort();
  check('only the edited one and the subtitles stay', left.join() === ['Clips\\Waves.srt', 'Sketchbook\\Teacup.png'].join(), left.join());
  await h.invoke('scan'); await idle(); await h.invoke('vault_encrypt').catch(() => {}); await idle();
  await h.invoke('vault_remove_originals', { password: PASSWORD, forGood: true }); await idle();
  left = walk(lib).map((f) => relative(lib, f));
  check('after encrypting the edited one, it goes too', left.join() === 'Clips\\Waves.srt', left.join());
  originals.set('Sketchbook\\Teacup.png', null);
  now = await rows();
  check('nothing is missing in Hizou', now.length === media.length && now.every((r) => r[23] === 2), now.map((r) => r[23]).join(''));

  // Looking at things
  await h.reload();
  for (const t of ['images', 'videos', 'folders']) { await page(t); p = await pictures(); check(`${t}: no broken pictures`, p.all > 0 && !p.broken.length, JSON.stringify(p.broken)); }
  await page('images'); await h.run(`document.querySelector('.hz-card').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:400,clientY:300}))`); await h.calm(); await shot('8-menu');
  const menu = await h.run(`return [...document.querySelectorAll('.hz-menu .gz-menu-item-label')].map(x=>x.textContent)`);
  check('the menu fits what it can do', menu.includes('Save a copy…') && !menu.includes('Show in File Explorer') && !menu.includes('Copy') && !menu.includes('Move to…'), menu.join());
  await h.key('Escape', 'Escape', 27); await h.calm();
  await sleep(500); await h.run(`const c=document.querySelector('.hz-card'); c.click(); c.click()`); await h.until(`document.querySelector('.hz-viewer img')`); await h.calm();
  p = await pictures('.hz-viewer img'); check('full size in the viewer', p.all > 0 && !p.broken.length && /\/file\//.test(await h.run(`return document.querySelector('.hz-viewer img').src`)), JSON.stringify(p)); await shot('9-viewer');
  await h.key('Escape', 'Escape', 27); await h.calm();
  await sleep(500); await h.run(`const c=document.querySelector('.hz-card'); c.click()`); // (not a double-click) await h.calm();
  check('details say where it is', /Only in Hizou, encrypted/.test(await h.run(`return document.querySelector('.hz-details')?.textContent??''`)));
  // (Copying the picture works too: that takes the clipboard, so it's in files.mjs.)
  check('copying the file says why not', /Save a copy/.test(await refused('copy_files', { files: [one('Fox.png')[0]] }) ?? ''));

  // Pieces, as the player and the previews ask for them
  const fid = one('Harbour.jpg')[0], piece = await h.run(`const r=await fetch('http://vault.localhost/file/${fid}',{headers:{range:'bytes=1000-1099'}}); return {s:r.status,n:(await r.arrayBuffer()).byteLength,c:r.headers.get('content-range'),k:r.headers.get('cache-control')}`).catch((e) => ({ e: e.message }));
  check('a piece of a picture', piece.s === 206 && piece.n === 100, JSON.stringify(piece));

  // Playing one for real
  await page('videos');
  await h.invoke('play', { queue: [id], at: 0, from: 0, place: 'front' }); await h.plays(''); await soon(async () => (await h.mpv('get_property', 'time-pos')) > 1); const first = String(await h.mpv('get_property', 'path'));
  await h.photo(join(work, '10-player.png'));
  await h.invoke('play', { queue: [one('Coast drive 1.mp4')[0]], at: 0, from: 12, place: 'front' });
  await soon(async () => { const t = await h.mpv('get_property', 'time-pos'); return t > 24.5 && String(await h.mpv('get_property', 'path')) !== first; }, 60000);
  await h.invoke('tab_close', { id: null }); await h.calm();
  now = await rows();
  const drive = now.find((r) => r[5] === 'Coast drive 1.mp4');
  check('an encrypted video plays, from 12 seconds on', drive[15] === 1 && drive[19] > 20 && drive[19] < 30, `plays ${drive[15]}, at ${drive[19]}`);

  // Shut gates
  await h.invoke('hide'); await h.calm();
  const behind = await h.run(`const g=async(u)=>{try{const r=await fetch(u,{cache:'no-store'});return r.status}catch(e){return 'x'}}; return [await g('http://vault.localhost/file/${fid}'),await g('http://vault.localhost/media/cover/${one('Fox.png')[1]}.jpg')]`);
  check('shut gates show no file and no cover', behind.every((x) => x === 'x' || x >= 400), behind.join());
  check('and take no orders', /shut/.test(await refused('vault_status')) && /shut/.test(await refused('vault_export', { files: [id], to: saved })) && /shut/.test(await refused('vault_put_back', { root: 1 })));
  await h.close();

  // After closing: what a nosy person with the disk sees. The browser part stops answering before it lets go of its files.
  await soon(() => walk(data).every((f) => { try { closeSync(openSync(f)); return true; } catch { return false; } }));
  const seen = readable(work, (f) => exe(f) || f.startsWith(lib) || /\.png$/.test(f) && !f.startsWith(data) || note(f));
  check('closed, nothing can be read', !seen.length, seen.slice(0, 8).join(' | '));
  const trace = readable(data, (f) => !web(f)).filter((t) => !/SQLite format 3$/.test(t)); // its own databases, without our names in them
  check('nor in the browser part\'s own files', !trace.length, trace.slice(0, 12).join(' | '));

  } else {
    // The same start without the page, a play in the history, and one file changed after it was encrypted.
    await h.invoke('play', { queue: [one('Coast drive 1.mp4')[0]], at: 0, from: 12, place: 'front' });
    if (!(await soon(async () => (await rows()).find((r) => r[5] === 'Coast drive 1.mp4')[15] === 1, 60000))) throw new Error('No play was counted');
    await h.invoke('tab_close', { id: null }); await h.calm();
    await h.invoke('gate_set', { old: '', new: PASSWORD }); key = await h.invoke('vault_begin', { password: PASSWORD }); await h.invoke('vault_confirm', { recovery: key }); await idle();
    await h.invoke('vault_folder', { path: vault }); const root = (await status()).roots[0].id; await h.invoke('vault_guard', { root, guard: 1 });
    await h.invoke('vault_encrypt'); await idle();
    writeFileSync(join(lib, 'Sketchbook', 'Teacup.png'), Buffer.concat([readFileSync(join(lib, 'Sketchbook', 'Teacup.png')), Buffer.from('edited')])); originals.set('Sketchbook\\Teacup.png', null);
    await h.invoke('vault_guard', { root, guard: 2 }); await h.invoke('vault_remove_originals', { password: PASSWORD, forGood: true }); await idle(); // (the edited one stays, as above)
    await h.invoke('scan'); await h.invoke('make_media'); await idle(); await h.invoke('vault_encrypt'); await idle(); // (its cover comes first, as when the page looks for changes)
    await h.invoke('vault_remove_originals', { password: PASSWORD, forGood: true }); await idle();
    left = walk(lib).map((f) => relative(lib, f)); check('only the subtitles stay outside', left.join() === 'Clips\\Waves.srt', left.join());
    await h.close();
  }

  if (part('back')) {
  // Opening it again, with the key and with the password
  h = await launch(data);
  await h.until(`document.querySelector('#wl-field')`); check('it starts shut and knows nothing', /shut/.test(await refused('library')));
  await enter('moon rabbit 13'); check('a wrong password stays out', !!(await h.run(`return !!document.querySelector('.wl')`)));
  await enter(key); await inside(); check('the recovery key opens it', (await rows()).length === media.length);
  const fox = (await rows()).find((r) => r[5] === 'Fox.png');
  check('favorites came through', fox[18] === 1);
  await h.invoke('scan'); await idle(); now = await rows();
  check('checking the folders loses nothing', now.length === media.length && now.every((r) => r[23] === 2));

  // Check, back up, break one, and mend it
  await h.invoke('vault_backup', { to: backup }); await idle();
  check('the backup is encrypted too', walk(backup).filter((f) => f.endsWith('.hzv')).length >= media.length && !readable(backup, exe).length, walk(backup).length);
  const victim = walk(vault).filter((f) => f.endsWith('.hzv')).sort((a, b) => statSync(b).size - statSync(a).size)[0], bytes = readFileSync(victim);
  bytes[Math.floor(bytes.length / 2)] ^= 0xff; writeFileSync(victim, bytes);
  await page('settings');
  await h.invoke('vault_check'); await idle(); const said = (await soon(async () => { const t = await toast(); return /came back/.test(t) && t; }, 5000)) || await toast(); console.log('     ' + said);
  check('a damaged file is found and mended', /came back from your backup/.test(said));
  await shot('11-safe');
  // Practising a rescue with the real program: nothing is written, and only the password or the recovery key opens it.
  const state = () => walk(backup).map((f) => `${f} ${statSync(f).size} ${statSync(f).mtimeMs}`).sort().join('\n'), was = state();
  check('a practice with a wrong password says so', /doesn't open the backup/.test(await refused('vault_practise', { password: 'moon rabbit 13' }) ?? ''));
  for (const password of [PASSWORD, key]) {
    await h.invoke('vault_practise', { password });
    const t = await soon(async () => { const t = await toast(); return /practice/i.test(t) && t; }, 60000);
    check('a practised rescue reads every file', /The practice worked/.test(t), t); await idle(); await soon(async () => !(await toast()), 8000);
  }
  check('the practice changed nothing in the backup', state() === was);

  // A copy to give away, deleting and bringing back
  await h.invoke('vault_export', { files: [one('Fox.png')[0], id], to: saved }); await idle();
  check('saved copies are the real thing', hash(join(saved, 'Fox.png')) === originals.get('Sketchbook\\Fox.png') && hash(join(saved, 'Waves.mp4')) === originals.get('Clips\\Waves.mp4'), readdirSync(saved).join());
  await h.invoke('delete_files', { files: [one('Moth.jpg')[0]] }); s = await status();
  check('a deleted one waits in the vault\'s bin', s.deleted === 1 && (await rows()).length === media.length, `${s.deleted} ${(await rows()).length}`);
  await h.invoke('vault_deleted', { back: true }); await h.calm();
  now = await rows(); const older = now.filter((r) => / \(2\)\.\w+$/.test(r[5]));
  check('and comes back, with the older version of another beside it', now.filter((r) => r[23] === 2).length === media.length + 1 && older.length === 1 && (await status()).deleted === 0, now.map((r) => `${r[5]} ${r[23]}`).join());
  await h.invoke('delete_files', { files: [older[0][0]] });

  // The way out without Hizou, from the vault and from the backup
  for (const [from, secret, to] of [[vault, PASSWORD, 'a'], [backup, key, 'b']]) {
    const r = spawnSync(join(from, existsSync(join(from, 'Hizou Rescue.exe')) ? '' : 'Hizou Vault backup', 'Hizou Rescue.exe'), [from, join(out, to)], { input: secret + '\r\n', encoding: 'utf8' });
    const got = new Map(walk(join(out, to)).map((f) => [f.split('\\').at(-1), hash(f)]));
    const bad = media.filter((f) => originals.get(f) && got.get(f.split('\\').at(-1)) !== originals.get(f));
    check(`Hizou Rescue gets everything out (${to})`, r.status === 0 && !bad.length && got.size >= media.length, `${got.size} files, ${bad.join()} ${r.status} ${bad.length ? r.stdout.slice(-400) : ''}`);
  }

  // The program dies while it's putting things back
  h.invoke('vault_put_back', { root: (await status()).roots[0].id }).catch(() => {}); await sleep(120); await h.close();
  h = await launch(data); await enter(); await inside(); await h.invoke('scan'); await idle();
  now = (await rows()).filter((r) => r[0] !== older[0][0]); check('cut off while putting back: nothing is lost', now.length === media.length && now.every((r) => !r[11]), `${now.length}, ${now.map((r) => r[23]).join('')}`);
  await h.invoke('vault_put_back', { root: (await status()).roots[0].id }); await idle();
  const back = media.filter((f) => originals.get(f) && (!existsSync(join(lib, f)) || hash(join(lib, f)) !== originals.get(f)));
  check('everything is back, the same to the byte', !back.length, back.join());
  now = await rows(); check('and ordinary again', now.every((r) => r[23] === 0), now.map((r) => r[23]).join(''));

  // Turning it off
  check('turning it off needs the password', !!(await refused('vault_off', { password: 'wrong password' })));
  await h.invoke('vault_off', { password: PASSWORD }); await idle(); await h.calm();
  check('not while a deleted file waits in the bin', await soon(async () => /empty the deleted files/.test(await toast()), 5000) && existsSync(join(data, 'library.vdb')), await toast());
  await h.invoke('vault_deleted', { back: false });
  await h.run('window.before = true'); await h.invoke('vault_off', { password: PASSWORD }); await h.until('!window.before', 60000); await inside(); await idle();
  check('the vault folder is gone too', !walk(vault).length, walk(vault).join());
  check('the library is ordinary again', existsSync(join(data, 'library.db')) && !existsSync(join(data, 'library.vdb')) && !(await h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).sealed`)));
  await page('images'); p = await pictures(); check('with its pictures', p.all > 5 && !p.broken.length && !p.from.join().includes('vault'), JSON.stringify(p).slice(0, 300));
  check('and its history', (await rows()).find((r) => r[5] === 'Coast drive 1.mp4')[15] === 1);
  }
  const odd = h.errors.filter((e) => !/Failed to load resource|vault\.localhost|favicon/.test(e)); check('no errors on the page', !odd.length, odd.slice(0, 3).join(' | '));
} catch (e) { fails++; console.log('FAIL', e.stack); await shot('x-failed').catch(() => {}); }
await h.close();
console.log(work);
console.log(fails ? `${fails} failed` : 'All good');
process.exit(fails ? 1 : 0);
