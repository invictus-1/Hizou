// The slower tools for videos on the phone, with made-up ones in "Hizou test photos/Make ...". Run as
//   node tests/make-phone.mjs <folder with the phone helpers pd.mjs and own2.mjs>
// Needs ffmpeg on the PC. The phone's own video chip makes them. "Hizou test" is force-stopped in the middle once.
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
const at = (f) => import(pathToFileURL(join(process.argv[2], f)));
const { ready, open: first, look, sums, ok, end, T, V, PW, sleep, adb, job } = await at('own2.mjs');
/** With the page let in too, not only Hizou's other half. */
const open = async () => { let p = await first(); if (await p.run(`return !!document.querySelector('.wl,.ph-setup')`)) { await p.run('setTimeout(()=>location.reload(),50)'); await sleep(2500); p.close(); p = await first(); } return p; };
const { raw, shot, swipe, key, stop: halt } = await at('pd.mjs');
// A new folder each time: the library remembers the names of an earlier run.
const D = `${T}/Make ${Date.now()}`, pc = join(tmpdir(), 'hizou-make-phone'); mkdirSync(pc, { recursive: true });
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
for (const f of (await p.invoke('phone_own')).folders.filter((f) => f.path.startsWith(T + '/Make'))) {
  const v = (await p.invoke('vault_status')).roots.find((r) => r.path === f.path);
  if (v && (v.guard || v.sealed)) { await job(p, 'vault_put_back', { root: f.id }); await p.invoke('vault_guard', { root: f.id, guard: 0 }); }
  await p.invoke('phone_remove', { id: f.id });
}
{ const old = (await p.invoke('bin_list')).all.filter((x) => x.place.startsWith(T + '/Make')); if (old.length) await p.invoke('bin_delete', { keys: old.map((x) => x.key) }); }
clip('lake.mp4', 440, '-g', '120');
const put = (name, ...a) => { ff(...a, join(pc, name)); raw('push', join(pc, name), `${D}/${name}`); };
put('tall.mp4', '-f', 'lavfi', '-i', 'testsrc2=s=480x640:r=25:d=6', '-c:v', 'libx264', '-pix_fmt', 'yuv420p'); // no sound, another shape
put('old.avi', '-f', 'lavfi', '-i', 'testsrc2=s=640x480:r=25:d=8', '-f', 'lavfi', '-i', 'sine=f=500:r=48000:d=8', '-c:v', 'mpeg4', '-q:v', '4', '-c:a', 'libmp3lame');
put('bright.mp4', '-f', 'lavfi', '-i', 'testsrc2=s=1920x1080:r=30:d=6,format=yuv420p10le', '-f', 'lavfi', '-i', 'sine=f=500:r=48000:d=6', '-c:v', 'libx265', '-preset', 'veryfast', '-x265-params', 'log-level=error:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:hdr10=1', '-color_primaries', 'bt2020', '-color_trc', 'smpte2084', '-colorspace', 'bt2020nc', '-tag:v', 'hvc1', '-c:a', 'aac');
put('long.mp4', '-f', 'lavfi', '-i', 'testsrc2=s=1920x1080:r=30:d=90', '-f', 'lavfi', '-i', 'sine=f=500:r=48000:d=90', '-c:v', 'libx264', '-preset', 'ultrafast', '-pix_fmt', 'yuv420p', '-c:a', 'aac');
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
const edges = () => [...adb('shell', 'dumpsys window | grep mSystemGestureExclusion=').matchAll(/\((\d+),(\d+),(\d+),(\d+)\)/g)].map((m) => m.slice(1).map(Number));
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
/** One moment of a video, small and gray. */
const gray = (f, at, vf = '') => execFileSync('ffmpeg', ['-v', 'error', '-ss', String(at), '-i', f, '-vf', `${vf}scale=48:27,format=gray`, '-frames:v', '1', '-f', 'rawvideo', '-']);
const apart = (a, b) => a.reduce((s, v, k) => s + Math.abs(v - b[k]), 0) / a.length;
const chip = (t) => p.run(`const b=[...document.querySelectorAll('.hz-cut-chips button')].find(b=>b.textContent===${JSON.stringify(t)}); if(!b) throw new Error('no chip '+${JSON.stringify(t)}); b.click()`);
const id = async (n) => (await live(n))[0];
const save = async (file, make, more = {}) => { const t = Date.now(), s = await job(p, 'cut_save', { wish: { parts: [{ file: await id(file), from: 0, to: null }], turn: 0, mute: false, replace: false, make: { crop: null, speed: 1, volume: 1, short: null, ...make }, ...more } }, 600000); console.log(`     (${file}: ${((Date.now() - t) / 1000).toFixed(1)} s)`); return s; };
const left = () => adb('shell', `run-as app.hizou.library.test find . -name "*.partial" || true`).trim();
try {
  const before = sums(D);
  await cut('lake.mp4'); await p.press('Exact cut'); await sleep(400); shot('m1-tools');
  await drag('a', 0.31); await drag('b', 0.72); await p.press('[aria-label="Begins at: one picture later"]'); await sleep(400);
  const a = await time(0), b = await time(1); ok('the handles stay where the finger leaves them', Math.abs(a - 6.2) < 0.7 && Math.abs(b - 14.4) < 0.7, `${a} ${b}`);
  await p.run(`const d=[...document.querySelectorAll('.hz-cut-deck')].pop(); d.scrollTop=9999`); await sleep(300); shot('m2-below');
  await p.press('Save as new clip'); await said('The new video is saved.', 180000);
  const f = pull('lake clip.mp4'); ok('exactly that long', Math.abs(Number(probe(f, 'format=duration')) - (b - a)) < 0.07, `${probe(f, 'format=duration')} ${b - a}`);
  ok('it begins with that picture', apart(gray(f, 0), gray(join(pc, 'lake.mp4'), a + 0.005)) < 5, apart(gray(f, 0), gray(join(pc, 'lake.mp4'), a + 0.005)));
  ok('the old files are untouched', Object.entries(before).every(([n, h]) => sums(D)[n] === h));

  await cut('lake.mp4'); await p.press('Crop'); await p.until(`document.querySelector('.hz-cut-cropbox canvas')`); await sleep(900); shot('m3-crop');
  const e = edges(), g = await box('.hz-crop-sw'), far = await box('.hz-cut-cropbox');
  ok('a finger from the side gets the corners', e.some((e) => e[1] <= g[1] && e[3] >= g[1] + g[3]), JSON.stringify({ e, g }));
  swipe(g[0] + g[2] / 2, g[1] + g[3] / 2, far[2] * 0.5, g[1] + g[3] / 2, 900); await sleep(500);
  const size = await p.run(`return document.querySelector('.hz-crop-size').textContent`), [cw, ch] = size.split(' × ').map(Number);
  ok('a finger moves them', cw > 560 && cw < 720 && ch === 720, size);
  await p.press('Use this part'); await sleep(1200); shot('m4-cropped');
  await p.press('Speed'); await chip('2×'); await sleep(700); await p.press('Smaller'); await sleep(300); await chip('480p'); await sleep(300); shot('m5-all');
  await p.press('Save as new clip'); await said('The new video is saved.', 180000);
  const k = pull('lake clip (2).mp4'), wh = probe(k, 'stream=width,height').replace(/,+$/, '').split(',').map(Number);
  ok('cropped, smaller and twice as fast', Math.abs(Number(probe(k, 'format=duration')) - 10) < 0.15 && Math.min(...wh) === Math.min(480, Math.round(wh[0])) && Math.abs(wh[0] / wh[1] - cw / ch) < 0.03, `${wh} ${probe(k, 'format=duration')}`);
  ok('the right part of the picture', apart(gray(k, 2), gray(join(pc, 'lake.mp4'), 4, `crop=${cw}:${ch}:${1280 - cw}:0,`)) < 7, apart(gray(k, 2), gray(join(pc, 'lake.mp4'), 4, `crop=${cw}:${ch}:${1280 - cw}:0,`)));

  // HDR: kept in 10 bits, or asked
  let s, asked = ''; try { s = await save('bright.mp4', { crop: [0, 0, 0.5, 1] }); } catch (x) { asked = String(x?.message ?? x); }
  if (s) { const h = pull('bright clip.mp4'), how = probe(h, 'stream=codec_name,pix_fmt,color_primaries,color_transfer'); ok('HDR stays HDR', /hevc/.test(how) && /10le/.test(how) && /smpte2084/.test(how) && /bt2020/.test(how), how + JSON.stringify(s)); ok('with the right pictures', apart(gray(h, 3), gray(join(pc, 'bright.mp4'), 3, 'crop=960:1080:0:0,')) < 6, apart(gray(h, 3), gray(join(pc, 'bright.mp4'), 3, 'crop=960:1080:0:0,'))); }
  else ok('HDR: it asks', /HDR can't be kept here/.test(asked), asked);
  s = await save('bright.mp4', { crop: [0.5, 0, 0.5, 1], plain: true }); const plain = (await rows()).find((r) => r[0] === s.sum?.made)?.[5];
  ok('or ordinary colours, when asked for', !!s.sum?.made && /(h264|hevc),yuv420p,bt709/.test(probe(pull(plain), 'stream=codec_name,pix_fmt,color_transfer')), probe(pull(plain), 'stream=codec_name,pix_fmt,color_transfer') + JSON.stringify(s));

  s = await save('old.avi', { speed: 0.5 }); ok('an old AVI, half as fast', !!s.sum?.made && Math.abs(length('old clip.mp4') - 16) < 0.2, JSON.stringify(s));
  const parts = [await id('lake.mp4'), await id('tall.mp4'), await id('old.avi')].map((file) => ({ file, from: 0, to: null }));
  s = await job(p, 'cut_save', { wish: { parts, turn: 0, mute: false, replace: false, make: {} } }, 600000);
  const all = s.sum?.made && pull('lake joined.mp4'); ok('three that do not match, joined', !!all && Math.abs(Number(probe(all, 'format=duration')) - 34) < 0.3 && probe(all, 'stream=width,height').startsWith('1280,720'), JSON.stringify(s) + (all && probe(all, 'format=duration')));
  ok('with the sound as long as the picture', Math.abs(Number(probe(all, 'stream=duration', 'a')) - Number(probe(all, 'stream=duration'))) < 0.2, probe(all, 'stream=duration', 'a'));

  // Force-stopped in the middle, in the place of the old one
  const was = sums(D), whole = () => Object.fromEntries(Object.entries(sums(D)).filter(([n]) => !/\.hizou-\w+\.partial$/.test(n))); // (that one is encrypted, and goes at the next start)
  await p.run(`window.__TAURI_INTERNALS__.invoke('cut_save',${JSON.stringify({ wish: { parts: [{ file: await id('long.mp4'), from: 0, to: null }], turn: 0, mute: false, replace: true, make: { crop: null, speed: 1, volume: 1, short: 480 } } })}).catch(()=>{}); return 1`);
  await sleep(4500); ok('it is at work', !!(await p.invoke('vault_status')).running); p.close(); halt(); await sleep(1500);
  ok('stopped in the middle: every file as it was', JSON.stringify(whole()) === JSON.stringify(was), Object.keys(sums(D)).join());
  p = await open(); await look(p); await sleep(1500); ok('and nothing is left over', !left() && Object.keys(sums(D)).length === Object.keys(was).length, left() + Object.keys(sums(D)).join());
  ok('the video is still there', Math.abs((await live('long.mp4'))[14] - 90) < 0.5);

  // Only in Hizou
  const root = (await p.invoke('phone_own')).folders.find((x) => D === x.path);
  if (root) {
    if (!(await p.invoke('vault_status')).on) { const w = await p.invoke('vault_begin', { password: PW }); await p.invoke('vault_confirm', { recovery: w }); await sleep(3000); p.close(); p = await open(); }
    if (!(await p.invoke('vault_status')).dirs.length) await p.invoke('phone_vault', { place: '/storage/emulated/0' });
    await p.invoke('vault_guard', { root: root.id, guard: 2 }); await job(p, 'vault_encrypt', {}, 300000); await job(p, 'vault_remove_originals', { password: PW, forGood: true });
    p.close(); p = await open(); await look(p);
    const n = (await rows()).filter((r) => r[23] === 2).length; s = await save('lake.mp4', { crop: [0.25, 0, 0.5, 1] });
    const made = (await rows()).filter((r) => /^lake clip/.test(r[5]) && r[23] === 2 && r[12] === 640 && r[13] === 720); ok('made again inside the vault', !!s.sum?.made && made.length === 1 && (await rows()).filter((r) => r[23] === 2).length === n + 1, JSON.stringify(s));
    ok('and nothing readable beside it', !Object.keys(sums(D)).length, Object.keys(sums(D)).join());
    await job(p, 'vault_put_back', { root: root.id }, 300000); await p.invoke('vault_guard', { root: root.id, guard: 0 });
    const last = sums(D); ok('put back, the old ones whole to the byte', Object.entries(before).every(([x, h]) => last[x] === h), Object.keys(last).join());
    const bin = (await p.invoke('bin_list')).all; if (bin.length) await p.invoke('bin_delete', { keys: bin.map((x) => x.key) });
    await p.invoke('phone_remove', { id: root.id });
  } else console.log('     (the folder belongs to a bigger one, so it was not encrypted)');
  ok('no errors in the page', !p.errors.filter((x) => /Error/.test(x) && !/ERR_|Failed to load/.test(x)).length, p.errors.slice(0, 3).join(' | '));
} catch (e) { ok('it got to the end', false, e.stack); try { shot('m-failed'); } catch { /* not in front */ } }
end();
