// Small things on the phone that only the real player and the real folder show. Run as
//   node tests/small-phone.mjs <folder with the phone helpers pd.mjs and own2.mjs>
// In "Hizou test" only: it damages that copy's own library on purpose and puts it back afterwards.
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
const at = (f) => import(pathToFileURL(join(process.argv[2], f)));
const { ready, open, ok, end, sleep, adb } = await at('own2.mjs');
const { swipe, key, home, start, stop, pid } = await at('pd.mjs');
await ready(900000);
/** The helper opens the gate behind the page's back, so the page is loaded once more. */
const into = async () => { let q = await open(); if (await q.run(`return !!document.querySelector('.wl,input[type=password]')`)) { await q.run('setTimeout(()=>location.reload(),50)'); await sleep(2500); q.close(); q = await open(); } return q; };
let p = await into();
const own = (cmd) => adb('shell', `run-as app.hizou.library.test sh -c '${cmd}'`).trim();
const soon = async (f, ms = 8000) => { for (const s = Date.now(); Date.now() - s < ms; await sleep(200)) if (await f()) return true; return false; };
const playing = () => { const me = pid(); return adb('shell', 'dumpsys audio').split('\n').some((l) => l.includes('AudioPlaybackConfiguration') && l.includes('/' + me + ' ') && l.includes('state:started')); };
const has = (sel) => p.run(`return !!document.querySelector(${JSON.stringify(sel)})`);
const shown = () => p.run(`return document.querySelector('.ph-mid .big')?.getAttribute('aria-label') ?? document.querySelector('.ph-mid')?.innerHTML.slice(0, 200)`);
const pos = () => p.run(`return Number(document.querySelector('.ph-line')?.getAttribute('aria-valuenow'))`);
const awake = async (sel) => { if (await has('.ph-player.bare')) { await p.press('.ph-player'); await sleep(400); } await p.press(sel); };
/** The bars come and go, and the page may still be turning: until its sheet is there. */
const more = async () => { for (let i = 0; i < 5 && !(await has('.ph-sheet')); i++) { await awake('[aria-label="Speed, sound and subtitles"]').catch(() => {}); await sleep(1000); } };
// (After a video the phone's own bar needs a moment to come back.)
const first = async () => { for (let i = 0; ; i++) { await sleep(700); try { await p.press('Videos'); break; } catch (e) { if (i > 4) throw e; } } await sleep(1200); await p.press('.ph-cell'); };
try {
  // Home right after the tap: nothing may go on sounding.
  await first(); home(); await sleep(3000); ok('Home at once: no sound', !playing());
  start(); await sleep(2500); ok('back again: it waits', !playing() && await soon(async () => ['Play', 'Play again'].includes(await shown())), await shown());
  // Over and over
  await awake('[aria-label="Close the video"]'); await soon(async () => !(await has('.ph-player'))); await first(); await soon(() => has('.ph-line')); await sleep(2500);
  await more(); await p.press('Play it again'); await sleep(400);
  ok('Play it again is on', await p.run(`return [...document.querySelectorAll('[role=radio]')].find(b=>b.textContent==='Play it again')?.getAttribute('aria-checked')`) === 'true');
  key('KEYCODE_BACK'); await sleep(900);
  const all = await p.run(`return Number(document.querySelector('.ph-line').getAttribute('aria-valuemax'))`), title = await p.run(`return document.querySelector('.ph-vbar span').textContent`);
  let high = 0; const over = await soon(async () => { const t = await pos(); if (t < high - 3) return true; high = Math.max(high, t); return false; }, (all + 8) * 1000);
  ok('at its end it starts over, the same one', over && title === await p.run(`return document.querySelector('.ph-vbar span').textContent`), `${high} of ${all}, now ${await pos()}, ${await shown()}`);
  await more(); await p.press('Stop'); await sleep(400); key('KEYCODE_BACK'); await sleep(900);
  // The next one, and closed at once: it stays closed.
  const [w, h] = JSON.parse(await p.run('return JSON.stringify([innerWidth*devicePixelRatio,innerHeight*devicePixelRatio])'));
  swipe(w * 0.8, h * 0.35, w * 0.2, h * 0.35, 160); await p.run(`document.querySelector('[aria-label="Close the video"]')?.click()`); await sleep(3500);
  ok('closed right after going to the next one: it stays closed', !(await has('.ph-player')) && !playing());

  // A damaged library: the newest backup comes, and without one an empty library. The damaged one is kept.
  const count = async () => (await p.invoke('library')).rows.length, n = await count(); p.close(); stop(); await sleep(900);
  // Encrypted, the library is library.vdb.
  const LIB = own('[ -s library/library.vdb ] && echo library.vdb || echo library.db');
  own('mkdir -p cache/keep cache/keep-b; cp library/library.* cache/keep/; cp library/backups/library-* library/backups/vault.key cache/keep-b/ 2>/dev/null; true');
  const spoil = () => own(`: > library/${LIB}-wal; dd if=/dev/zero of=library/${LIB} bs=4096 count=2 conv=notrunc 2>/dev/null; true`);
  try {
    spoil(); p = await into(); await sleep(1500);
    ok('a damaged library: it says that the backup came back', /damaged, so the backup from/.test(await p.run('return document.body.innerText')));
    ok('and has files in it', (await count()) > 0, `${await count()} of ${n}`);
    ok('the damaged one is kept', own('ls library').split(/\s+/).filter((f) => /^library.*\.(db|damaged)|damaged/.test(f)).length > 1, own('ls library'));
    p.close(); stop(); await sleep(900); p = await into(); await sleep(1500); ok('it says so once', !/was damaged/.test(await p.run('return document.body.innerText')));
    p.close(); stop(); await sleep(900); own('mkdir -p cache/away; mv library/backups/library-* cache/away/ 2>/dev/null; true'); spoil();
    if (LIB === 'library.db') { p = await into(); await sleep(1500); ok('without a backup it starts empty and says so', /no good backup/.test(await p.run('return document.body.innerText')) && (await count()) === 0); }
    else { const why = await into().then(() => 'it opened', String); ok('encrypted and without a backup: it says what is wrong', /no good backup/.test(why), why); }
  } finally {
    p.close(); stop(); await sleep(900); own('cp cache/keep/library.* library/; mkdir -p library/backups; cp cache/keep-b/* library/backups/');
  }
  p = await into(); await sleep(1500); ok('put back for the next test', (await count()) === n, `${await count()} of ${n}`);
  ok('no errors in the page', !p.errors.filter((e) => /Error/.test(e) && !/ERR_|Failed to load/.test(e)).length, p.errors.slice(0, 3).join(' | '));
} catch (e) { ok('it ran to the end', false, e.stack); }
p.close(); end();
