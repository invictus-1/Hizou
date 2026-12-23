// The slower tools for videos on the PC, on made-up ones only: node tests/make.mjs <empty work folder> [exact | others | vault]
// Cuts at the exact picture, crops, changes the speed, the volume and the size, joins ones that don't match, takes
// an old kind (AVI), and does it again with Maximum security on. Needs ffmpeg.
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, readdirSync, readFileSync, existsSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { launch, readable, sleep, soon } from './drive.mjs';

const only = process.argv[3], part = (p) => !only || only === p;
const work = resolve(process.argv[2]), data = join(work, 'data'), vids = join(work, 'vids'), vault = join(work, 'vault');
for (const d of [data, vids, vault]) mkdirSync(d, { recursive: true });
const ff = (...a) => execFileSync('ffmpeg', ['-v', 'error', '-y', ...a]);
const test = (s, d, hz) => ['-f', 'lavfi', '-i', `testsrc2=s=${s}:r=25:d=${d}`, '-f', 'lavfi', '-i', `sine=f=${hz}:r=48000:d=${d}`];
const X264 = ['-c:v', 'libx264', '-preset', 'veryfast', '-pix_fmt', 'yuv420p', '-g', '100', '-keyint_min', '100', '-sc_threshold', '0', '-bf', '3', '-c:a', 'aac'];
ff(...test('1920x1080', 20, 440), ...X264, join(vids, 'coast.mp4'));
if (part('others')) ff(...test('480x640', 8, 660), ...X264, join(vids, 'tall.mp4'));
if (part('others')) ff(...test('640x480', 12, 550), '-c:v', 'mpeg4', '-q:v', '4', '-bf', '0', '-c:a', 'libmp3lame', join(vids, 'old.avi'));
const probe = (f, what, stream = 'v') => execFileSync('ffprobe', ['-v', 'error', '-select_streams', stream, '-show_entries', what, '-of', 'csv=p=0', join(vids, f)]).toString().trim().replace(/,+$/, '');
const dur = (f) => Number(probe(f, 'format=duration'));
const START = readdirSync(vids).length;
/** How loud, in dB. */
const loud = (f) => Number(/mean_volume: (-?[\d.]+)/.exec(spawnSync('ffmpeg', ['-hide_banner', '-i', join(vids, f), '-af', 'volumedetect', '-vn', '-f', 'null', '-'], { encoding: 'utf8' }).stderr)?.[1]);
/** Where a video can be cut without making it again. (How ffmpeg places them depends on the PC's number of threads.) */
const places = (f) => execFileSync('ffprobe', ['-v', 'error', '-select_streams', 'v', '-skip_frame', 'nokey', '-show_entries', 'frame=pts_time', '-of', 'csv=p=0', join(vids, f)]).toString().split(/[\s,]+/).filter(Boolean).map(Number);
const nearest = (l, t) => l.reduce((a, b) => (Math.abs(b - t) < Math.abs(a - t) ? b : a));
/** One moment of a video, small and gray. */
const gray = (f, at, vf = '', size = '48:27') => execFileSync('ffmpeg', ['-v', 'error', '-ss', String(at), '-i', join(vids, f), '-vf', `${vf}scale=${size},format=gray`, '-frames:v', '1', '-f', 'rawvideo', '-']);
const apart = (a, b) => a.reduce((s, v, k) => s + Math.abs(v - b[k]), 0) / a.length;

let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const h = await launch(data);
const shot = (n) => h.photo(join(work, n + '.png'));
const has = (sel) => h.run(`return !!document.querySelector(${JSON.stringify(sel)})`);
const text = (sel) => h.run(`return document.querySelector(${JSON.stringify(sel)})?.textContent ?? ''`);
const button = (t, within = 'body') => h.run(`const b=[...document.querySelectorAll(${JSON.stringify(within + ' button')})].find(b=>b.textContent.trim().startsWith(${JSON.stringify(t)})||b.title===${JSON.stringify(t)}||b.getAttribute('aria-label')===${JSON.stringify(t)}); if(!b) throw new Error('no button '+${JSON.stringify(t)}); if(b.disabled) throw new Error('button off: '+${JSON.stringify(t)}); b.click()`);
const mouse = (type, [x, y], buttons = 1) => h.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons, clickCount: 1 });
const box = async (sel) => JSON.parse(await h.run(`const b=document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect(); return JSON.stringify([b.x,b.y,b.width,b.height])`));
/** Drags a handle to a part of the line. */
const drag = async (hand, to) => {
  const b = await box(`.hz-cut-hand.${hand}`), l = await box('.hz-cut-line'), y = b[1] + b[3] / 2, from = b[0] + b[2] / 2, x = l[0] + l[2] * to;
  await mouse('mousePressed', [from, y]);
  for (let k = 1; k <= 10; k++) { await mouse('mouseMoved', [from + ((x - from) * k) / 10, y]); await sleep(25); }
  await mouse('mouseReleased', [x, y], 0); await h.calm();
};
const at = (n) => h.run(`return document.querySelectorAll('.hz-cut-at b')[${n}].textContent`);
const secs = (t) => t.split(':').reduce((a, x) => a * 60 + Number(x), 0);
const rows = () => h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).rows`);
const row = async (name) => (await rows()).find((r) => r[5] === name);
const idle = async (ms = 120000) => { if (!(await soon(async () => !(await h.invoke('vault_status')).running, ms))) throw new Error('A job took too long'); await h.calm(); };
/** Right-click, as a person would. */
const menu = async (name, item) => { await h.run(`[...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name').textContent===${JSON.stringify(name)}).querySelector('.hz-pic').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:400,clientY:300}))`); await h.until(`document.querySelector('.hz-menu')`); await button(item, '.hz-menu'); };
const open = async (name) => { await menu(name, 'Trim and cut'); await h.until(`document.querySelectorAll('.hz-cut-at b').length===2 && !document.querySelector('.hz-editor-wait')`); await h.calm(); };
const said = async (what, ms = 60000) => { await h.until(`document.querySelector('.hz-toast')?.textContent.includes(${JSON.stringify(what)})`, ms); await h.calm(); };
const files = () => readdirSync(vids).sort().join(', ');

const chip = (t) => h.run(`const b=[...document.querySelectorAll('.hz-cut-chips button')].find(b=>b.textContent===${JSON.stringify(t)}); if(!b) throw new Error('no chip '+${JSON.stringify(t)}); b.click()`);
const ways = () => h.run(`return [...document.querySelectorAll('.hz-cut-tools button')].map(b=>b.textContent+(b.disabled?' (off)':'')).join(', ')`);

try {
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.run(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"videos"}'); localStorage.setItem('hizou.sort','{"by":"name","desc":false,"seed":1}')`);
  await h.invoke('add_root', { path: vids });
  await h.remap();
  await h.until(`document.querySelectorAll('.hz-card').length === ${START} && !document.querySelector('.hz-job')`, 200000); await h.calm();
  const before = Object.fromEntries(readdirSync(vids).map((f) => [f, readFileSync(join(vids, f))]));

  if (part('exact')) {
  // At the exact picture
  const keys = places('coast.mp4');
  await open('coast'); await drag('a', 0.27);
  const far = secs(await at(0));
  check('without it, the handle jumps to a place that can be cut', keys.length > 3 && Math.abs(far - nearest(keys, 5.4)) < 0.02, `${far}, of ${keys.join()}`);
  await button('Exact cut'); await h.calm();
  await drag('a', 0.27); await drag('b', 0.61);
  const step = secs(await at(0)); await button('Begins at: one picture later'); await h.calm();
  const [a, b] = [secs(await at(0)), secs(await at(1))];
  check('with it, it stays where it is dropped', Math.abs(a - 5.4) < 0.15 && Math.abs(b - 12.2) < 0.15, `${a} ${b}`);
  check('an arrow goes one picture on', Math.abs(a - step - 0.04) < 0.011, a - step);
  check('it says that it takes longer', /made again/.test(await text('.hz-cut-note')), await text('.hz-cut-note'));
  await shot('1-exact');
  await button('Save as new clip'); await said('The new video is saved.', 180000);
  check('exactly that long', Math.abs(dur('coast clip.mp4') - (b - a)) < 0.06, `${dur('coast clip.mp4')} ${b - a}`);
  // Not the one before or after it. (ffmpeg takes the first one from that moment on, so ask for a little earlier.)
  const first = gray('coast clip.mp4', 0, '', '160:90'), [prev, that, next] = [a - 0.06, a - 0.02, a + 0.02].map((t) => apart(first, gray('coast.mp4', t, '', '160:90')));
  check('it begins with that picture', that < prev / 2 && that < next / 2, `${prev} ${that} ${next}`);

  // Everything else at once
  await open('coast'); await button('Crop'); await h.until(`document.querySelector('.hz-cut-cropbox canvas')`); await h.calm(); await shot('2-crop');
  await chip('Square'); await h.calm(); await button('Use this part'); await h.calm(); await shot('3-cropped');
  await button('Turn'); await h.calm(); await shot('4-turned');
  await button('Speed'); await chip('2×'); await button('Volume');
  await h.run(`const i=document.querySelector('.hz-cut-loud input'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(i,'50'); i.dispatchEvent(new Event('input',{bubbles:true}))`); await h.calm();
  await button('Smaller'); await h.calm(); await chip('480p'); await h.calm();
  check('the buttons say what is chosen', /Cropped, Speed 2×, Volume 50%, Smaller: 480p/.test(await ways()), await ways());
  check('and the new length', Math.abs(secs((await text('.hz-cut-left')).replace('New length ', '')) - 10) < 0.05, await text('.hz-cut-left'));
  // Its clock beside a real one.
  const tick = async () => [secs((await text('.hz-cut-time')).split(' / ')[0]), performance.now() / 1000];
  await button('Play what stays (Space)'); await soon(async () => (await tick())[0] > 0.5); const one = await tick(); await sleep(2000); const two = await tick(); await h.key(' ', 'Space', 32);
  const went = (two[0] - one[0]) / (two[1] - one[1]);
  check('it plays twice as fast', went > 1.5 && went < 2.5, went); await shot('5-all');
  await h.until(`!document.querySelector('.hz-toast')`); await button('Save as new clip'); await said('The new video is saved.', 180000);
  check('the right size and length', probe('coast clip (2).mp4', 'stream=width,height') === '480,480' && Math.abs(dur('coast clip (2).mp4') - 10) < 0.1, `${probe('coast clip (2).mp4', 'stream=width,height')} ${dur('coast clip (2).mp4')}`);
  check('the right part of the picture, turned', apart(gray('coast clip (2).mp4', 2), gray('coast.mp4', 4, 'crop=1080:1080,transpose=1,')) < 6, apart(gray('coast clip (2).mp4', 2), gray('coast.mp4', 4, 'crop=1080:1080,transpose=1,')));
  check('half as loud', Math.abs(loud('coast.mp4') - loud('coast clip (2).mp4') - 6) < 1, `${loud('coast.mp4')} ${loud('coast clip (2).mp4')}`);
  check('the old ones are untouched', Object.entries(before).every(([f, x]) => readFileSync(join(vids, f)).equals(x)));

  // Back to copying: the handles go to places again.
  await open('coast'); await button('Exact cut'); await drag('a', 0.27); await button('Exact cut'); await h.calm();
  const again = secs(await at(0)); check('off again, the handle goes to a place that can be cut', Math.abs(again - nearest(keys, 5.4)) < 0.02, again);
  await button('Start over'); await h.calm(); await h.key('Escape', 'Escape', 27); await h.calm();

  }
  if (part('others')) {
  // An old kind that can't be cut as it is
  await open('old'); check('AVI opens, and is made again', /can't be cut as it is/.test(await text('.hz-cut-note')), await text('.hz-cut-note')); await shot('6-avi');
  await drag('a', 0.4); await button('Replace'); await said('in the Bin for 30 days', 180000);
  const now = readdirSync(vids).find((f) => f.startsWith('old')); check('it became an ordinary video', now === 'old.mp4' && Math.abs(dur(now) - 7.2) < 0.2, files());
  const bin = (await h.invoke('bin_list')).all; check('the old one is in the Bin', bin.length === 1 && bin[0].older, JSON.stringify(bin));
  const back = await h.invoke('bin_restore', { keys: [bin[0].key] }); await h.invoke('scan'); await h.calm();
  check('and comes back whole', back.done === 1 && existsSync(join(vids, 'old.avi')) && readFileSync(join(vids, 'old.avi')).equals(before['old.avi']), files());

  // Joining ones that don't match
  const select = (names) => h.run(`for (const n of ${JSON.stringify(names)}) { const c=[...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name').textContent===n); c.querySelector('.hz-pic').dispatchEvent(new MouseEvent('click',{bubbles:true,ctrlKey:true})); await new Promise(r=>setTimeout(r,120)); }`);
  await select(['coast', 'tall']); await button('Join', '.hz-picked'); await h.until(`document.querySelector('.hz-join .hz-wrong')`);
  await h.run(`[...document.querySelectorAll('.hz-join .hz-check')].find(l=>/Make them again/.test(l.textContent)).querySelector('input').click()`); await h.calm(); await shot('7-join');
  await button('Join', '.hz-join'); await said('The new video is saved.', 240000);
  check('joined, as big as the first', Math.abs(dur('coast joined.mp4') - 28) < 0.2 && probe('coast joined.mp4', 'stream=width,height') === '1920,1080', `${dur('coast joined.mp4')} ${probe('coast joined.mp4', 'stream=width,height')}`);
  if (await has('.hz-picked')) await button('Done', '.hz-picked'); await h.calm();

  // Stopped in the middle
  const n = files(), [film] = await row('coast.mp4');
  const wish = { parts: [{ file: film, from: 0, to: null }], turn: 0, mute: false, replace: true, make: { crop: [0, 0, 0.5, 0.5], speed: 0.25, volume: 1, short: null } };
  await h.invoke('cut_save', { wish }); check('it is at work', !!(await soon(async () => (await h.invoke('vault_status')).running))); await h.invoke('vault_stop'); await idle();
  check('stopped: nothing new, nothing gone', files() === n && readFileSync(join(vids, 'coast.mp4')).equals(before['coast.mp4']), files());

  }
  if (part('vault')) {
  // With Maximum security on
  const WORD = 'moon rabbit 12';
  await h.invoke('gate_set', { old: '', new: WORD });
  // The previews of the new videos may still be in the making.
  await h.invoke('vault_confirm', { recovery: await h.invoke('vault_begin', { password: WORD }) });
  await idle();
  await h.invoke('vault_folder', { path: vault });
  await h.invoke('vault_guard', { root: 1, guard: 2 }); await h.invoke('vault_encrypt'); await idle(240000);
  await h.invoke('vault_remove_originals', { password: WORD, forGood: true }); await idle();
  await h.reload(); await h.until(`document.querySelectorAll('.hz-card').length >= ${START}`, 30000); await h.calm();
  const walk = (dir) => (existsSync(dir) ? readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)])) : []);
  const bare = () => [...walk(vault), ...walk(vids), ...walk(join(data, 'media'))].filter((f) => { try { return readable(readFileSync(f)); } catch { return false; } });
  check('only Hizou has them now', !bare().length, bare().join());
  await open('coast'); await button('Crop'); await h.until(`document.querySelector('.hz-cut-cropbox canvas')`); await h.calm(); await chip('4:3'); await button('Use this part'); await h.calm();
  await h.until(`!document.querySelector('.hz-toast')`); await button('Save as new clip'); let seen = [];
  for (let k = 0; k < 400; k++) { seen = bare(); if (seen.length || /is saved/.test(await text('.hz-toast'))) break; await sleep(120); }
  check('nothing of it can be read on the disk, not even meanwhile', !seen.length, seen.join()); await idle(180000);
  // (Its length is written down with its cover, a moment later.)
  const made = await soon(async () => (await rows()).find((r) => /^coast clip/.test(r[5]) && r[23] === 2 && r[12] === 1440 && r[14]), 60000) ?? (await rows()).find((r) => /^coast clip/.test(r[5]));
  check('the new one is only in the vault', !!made && made[13] === 1080 && Math.abs(made[14] - 20) < 0.2, JSON.stringify(made)); await shot('8-vault');
  }
  const errors = h.errors.filter((e) => !/vault\.localhost|media\.hizou/.test(e));
  check('no errors in the page', !errors.length, errors.join(' | '));
} catch (e) { console.log('FAIL', e.stack ?? e); await shot('failed').catch(() => {}); fails++; } finally { await h.close(); }
console.log(fails ? `${fails} failed` : 'all good');
process.exit(fails ? 1 : 0);
