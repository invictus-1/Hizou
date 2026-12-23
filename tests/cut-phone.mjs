// Cutting videos on the phone, with made-up ones in "Hizou test photos/Cut". Run as
//   node tests/cut-phone.mjs <folder with the phone helpers pd.mjs and own2.mjs>
// Needs ffmpeg on the PC. Everything is done with real touches, in "Hizou test" only.
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
const at = (f) => import(pathToFileURL(join(process.argv[2], f)));
const { ready, open: first, look, sums, ok, end, T, V, PW, sleep, adb, job } = await at('own2.mjs');
/** With the page let in too, not only Hizou's other half. */
const open = async () => { let p = await first(); if (await p.run(`return !!document.querySelector('.wl,.ph-setup')`)) { await p.run('setTimeout(()=>location.reload(),50)'); await sleep(2500); p.close(); p = await first(); } return p; };
const { raw, shot, swipe, key, OUT } = await at('pd.mjs');
// A new folder each time: the library remembers the names of an earlier run.
const D = `${T}/Cut ${Date.now()}`, pc = join(tmpdir(), 'hizou-cut-phone'); mkdirSync(pc, { recursive: true });
const ff = (...a) => execFileSync('ffmpeg', ['-v', 'error', '-y', ...a]);
const clip = (name, hz, ...more) => { ff('-f', 'lavfi', '-i', 'testsrc2=s=1280x720:r=30:d=20', '-f', 'lavfi', '-i', `sine=f=${hz}:r=48000:d=20`, '-c:v', 'libx264', '-preset', 'veryfast', '-pix_fmt', 'yuv420p', '-g', '30', '-bf', '2', '-c:a', 'aac', ...more, join(pc, name)); raw('push', join(pc, name), `${D}/${name}`); };
const pull = (name) => { raw('pull', `${D}/${name}`, join(pc, 'back.mp4')); return join(pc, 'back.mp4'); };
const probe = (f, what, s = 'v') => execFileSync('ffprobe', ['-v', 'error', '-select_streams', s, '-show_entries', what, '-of', 'csv=p=0', f]).toString().trim();
const length = (name) => Number(probe(pull(name), 'format=duration'));

await ready(); console.log('the phone is ready');
adb('shell', `mkdir -p "${D}"`);
let p = await open();
for (let i = 0; i < 5 && (await p.run(`return !!document.querySelector('.ph-viewer,.ph-player,.ph-sheet,.hz-cutter')`)); i++) { key('KEYCODE_BACK'); await sleep(700); if (await p.run(`return /Leave without/.test(document.querySelector('.hz-dialog')?.textContent??'')`)) await p.press('Leave'); }
if (!(await p.invoke('phone_start')).access) { console.log('Hizou test may not see files yet'); process.exit(2); }
// What an earlier run left: made-up files of this test, in a folder of its own.
const rows = async () => (await p.invoke('library')).rows, live = async (n) => (await rows()).find((r) => r[5] === n && !r[11]);
for (const f of (await p.invoke('phone_own')).folders.filter((f) => f.path.startsWith(T + '/Cut'))) {
  const v = (await p.invoke('vault_status')).roots.find((r) => r.path === f.path);
  if (v && (v.guard || v.sealed)) { await job(p, 'vault_put_back', { root: f.id }); await p.invoke('vault_guard', { root: f.id, guard: 0 }); }
  await p.invoke('phone_remove', { id: f.id });
}
{ const old = (await p.invoke('bin_list')).all.filter((x) => x.place.startsWith(T + '/Cut')); if (old.length) await p.invoke('bin_delete', { keys: old.map((x) => x.key) }); }
clip('lake.mp4', 440); clip('hill.mp4', 660);
// The folders of earlier tests go out of the list first (their files stay): they hold videos of the same names.
for (const f of (await p.invoke('phone_own')).folders.filter((f) => /\/(Cut|Make|Next|Wall) \d+$/.test(f.path) && f.path !== D)) await p.invoke('phone_remove', { id: f.id });
if (!(await p.invoke('phone_own')).folders.some((f) => f.path === D || D.startsWith(f.path + '/'))) await p.invoke('phone_add', { paths: [D] });
await look(p); p.close(); p = await open(); await look(p);
const said = async (what, ms = 60000) => { await p.until(`document.querySelector('.hz-toast')?.textContent.includes(${JSON.stringify(what)})`, ms); await sleep(900); };
const box = (sel) => p.run(`const b=document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect(); const d=devicePixelRatio; return [b.x*d,b.y*d,b.width*d,b.height*d]`);
const drag = async (hand, to) => { const b = await box(`.hz-cut-hand.${hand}`), l = await box('.hz-cut-line'); swipe(b[0] + b[2] / 2, b[1] + b[3] / 2, l[0] + l[2] * to, b[1] + b[3] / 2, 900); await sleep(1200); };
const time = (n) => p.run(`const [m,s]=document.querySelectorAll('.hz-cut-at b')[${n}].textContent.split(':'); return m*60+Number(s)`);
const now = () => p.run(`const [m,s]=document.querySelector('.hz-cut-time').textContent.split(' / ')[0].split(':'); return m*60+Number(s)`);
/** Where the sides of the screen are Hizou's, in Android's own words: the top and the bottom of it. Elsewhere a finger from the side goes back. */
const edges = () => adb('shell', 'dumpsys window | grep mSystemGestureExclusion=').match(/\((\d+),(\d+),(\d+),(\d+)\)/)?.slice(1).map(Number);
/** From the wall, as a person would: play it, its details, the scissors. */
const cut = async (name) => {
  const id = (await live(name))[0];
  await p.press('Videos'); await sleep(1800);
  await p.until(`document.querySelector('.ph-cell')`);
  for (let i = 0; i < 60 && !(await p.run(`return !!document.querySelector('[data-file="${id}"]')`)); i++) { await p.run(`(document.querySelector('.ph-scroll,.ph-wall')||document.scrollingElement).scrollBy(0, innerHeight*0.8)`); await sleep(250); }
  await p.press(`[data-file="${id}"]`); await p.until(`document.querySelector('.ph-player')`); await sleep(1500);
  if (!(await p.run(`return !!document.querySelector('[aria-label="Details"]')`))) { await p.press('.ph-player'); await sleep(500); }
  await p.press('[aria-label="Details"]'); await p.until(`document.querySelector('[aria-label="Trim and cut"]')`); await sleep(700);
  await p.press('[aria-label="Trim and cut"]'); await p.until(`document.querySelectorAll('.hz-cut-at b').length===2&&!document.querySelector('.hz-editor-wait')`); await sleep(1500);
};
try {
  const before = sums(D);
  await cut('lake.mp4'); shot('c1-open');
  const e = edges(), ha = await box('.hz-cut-hand.a'), hb = await box('.hz-cut-hand.b');
  ok('a finger from the side gets the handles', !!e && e[0] === 0 && e[2] >= hb[0] + hb[2] && e[1] <= ha[1] && e[3] >= ha[1] + ha[3], JSON.stringify({ e, ha, hb }));
  // Is there really a picture, and only where it belongs?
  const pic = join(OUT, 'c1-open.png'), st = await box('.hz-cut-stage');
  const colours = execFileSync('ffmpeg', ['-v', 'error', '-i', pic, '-vf', `crop=${Math.round(st[2])}:${Math.round(st[3])}:${Math.round(st[0])}:${Math.round(st[1])},scale=48:27`, '-frames:v', '1', '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-']);
  let bright = 0; for (let i = 0; i < colours.length; i += 3) if (Math.max(colours[i], colours[i + 1], colours[i + 2]) > 150) bright++;
  ok('the video shows in its place', bright > 200, bright);
  await p.press('.hz-cut-deck [aria-label^="Play"]'); await sleep(2000); await p.press('.hz-cut-deck [aria-label="Pause"]'); await sleep(300);
  const t = await now(); ok('it plays and stops', t > 0.5 && t < 4, t);
  await drag('a', 0.3); await drag('b', 0.75);
  const a = await time(0), b = await time(1); ok('a finger moves both handles', Math.abs(a - 6) < 1.1 && Math.abs(b - 15) < 1.1, `${a} ${b}`);
  shot('c2-trimmed');
  await p.press('Save as new clip'); await said('The new video is saved.');
  ok('a new clip of the right length', Math.abs(length('lake clip.mp4') - (b - a)) < 0.2, length('lake clip.mp4'));
  ok('the old files are untouched', Object.entries(before).every(([f, h]) => sums(D)[f] === h));
  ok('it is in the library', !!(await live('lake clip.mp4')));

  await cut('hill.mp4'); await p.press('Cut this part out'); await sleep(1500);
  const c = await time(0), d = await time(1); ok('something in the middle is marked', c > 4 && d > c + 3, `${c} ${d}`);
  await p.press('Turn'); await sleep(300); await p.press('Remove sound'); await sleep(700); shot('c3-middle');
  await p.press('Save this frame'); await said('beside the video'); ok('the frame is saved', Object.keys(sums(D)).some((f) => /hill at .*\.jpg/.test(f)), Object.keys(sums(D)).join());
  await p.press('Replace'); await said('in the Bin for 30 days');
  const f = pull('hill.mp4'), n = Number(probe(f, 'format=duration'));
  ok('replaced: without the middle, the sound, and turned', Math.abs(n - (20 - (d - c))) < 0.2 && !probe(f, 'stream=codec_name', 'a') && /90/.test(probe(f, 'stream_side_data=rotation')), n);
  const kept = (await p.invoke('bin_list')).all.filter((x) => x.name === 'hill.mp4' && x.older); ok('the old one is in the Bin', kept.length >= 1);
  const back = await p.invoke('bin_restore', { keys: [kept[0].key] }); await sleep(800);
  // With Maximum security on already (from an earlier run), it comes back encrypted, and is compared at the end.
  const all = sums(D), sealed = kept[0].key.startsWith('v:'); ok('and comes back', back.done === 1 && (sealed ? back.sealed === 1 && !!(await live('hill (2).mp4')) : Object.values(all).includes(before['./hill.mp4'])), JSON.stringify(back) + Object.keys(all).join());
  await look(p);

  await cut('lake.mp4'); await drag('a', 0.5); key('KEYCODE_BACK'); await sleep(700);
  ok('going back asks first', await p.run(`return /Leave without saving/.test(document.querySelector('.hz-dialog')?.textContent??'')`)); shot('c4-leave');
  await p.press('Leave'); await sleep(700); ok('and leaves', !(await p.run(`return !!document.querySelector('.hz-cutter')`))); ok('and the sides go back again', !edges(), edges());

  // Joining, as the page asks for it
  const ids = [(await live('lake.mp4'))[0], (await live('lake clip.mp4'))[0]], parts = await p.invoke('cut_fits', { ids, mute: false });
  ok('two of one kind fit', parts.length === 2);
  const s = await job(p, 'cut_save', { wish: { parts, turn: 0, mute: false, replace: false } });
  ok('joined', !!s.sum?.made && Math.abs(length('lake joined.mp4') - 20 - (b - a)) < 0.4, JSON.stringify(s));

  // Only in Hizou: nothing of it is ever readable
  const root = (await p.invoke('phone_own')).folders.find((x) => D === x.path || D.startsWith(x.path + '/'));
  if (root.path === D) {
    if (!(await p.invoke('vault_status')).on) { const k = await p.invoke('vault_begin', { password: PW }); for (let i = 0; ; i++) { try { await p.invoke('vault_confirm', { recovery: k }); break; } catch (e) { if (i > 60 || !/still busy/.test(String(e))) throw e; await sleep(1000); } } await sleep(3000); p.close(); p = await open(); }
    if (!(await p.invoke('vault_status')).dirs.length) await p.invoke('phone_vault', { place: '/storage/emulated/0' });
    await p.invoke('vault_guard', { root: root.id, guard: 2 }); await job(p, 'vault_encrypt'); await job(p, 'vault_remove_originals', { password: PW, forGood: true });
    ok('only Hizou has them', !Object.keys(sums(D)).length, Object.keys(sums(D)).join());
    p.close(); p = await open(); await look(p);
    await cut('lake.mp4'); await drag('b', 0.5); shot('c5-vault'); await p.press('Replace'); await said('in the Bin for 30 days');
    ok('nothing readable beside it', !Object.keys(sums(D)).length);
    const r = await live('lake.mp4'); ok('the new one is in the vault', r && r[23] === 2 && Math.abs(r[14] - 10) < 1.2, JSON.stringify(r));
    const log = await p.invoke('problem_log'); ok('the problem log is there, without times', log.on && !/\d\d:\d\d/.test(log.report), log.report);
    ok('and no file of it', !/problems\.txt/.test(adb('shell', 'run-as app.hizou.library.test find . -name "problems*" || true')));
    await job(p, 'vault_put_back', { root: root.id }); await p.invoke('vault_guard', { root: root.id, guard: 0 });
    const last = sums(D); ok('put back, the old ones whole to the byte', Object.keys(last).length >= 5 && Object.values(last).includes(before['./hill.mp4']), Object.keys(last).join());
    // So that the other tests find the library without them. (Only made-up files are in this bin.)
    const bin = (await p.invoke('bin_list')).all; if (bin.length) await p.invoke('bin_delete', { keys: bin.map((x) => x.key) });
    await p.invoke('phone_remove', { id: root.id });
  } else console.log('     (the folder belongs to a bigger one, so it was not encrypted)');
  ok('no errors in the page', !p.errors.filter((e) => /Error/.test(e) && !/ERR_|Failed to load/.test(e)).length, p.errors.slice(0, 3).join(' | '));
} catch (e) { ok('it got to the end', false, e.stack); try { shot('c-failed'); } catch { /* not in front */ } }
end();
