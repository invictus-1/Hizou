// Cutting videos on the PC, on made-up ones only: node tests/cut.mjs <empty work folder> [trim | join | vault]
// Trims, cuts out the middle, turns, removes the sound, saves a frame, replaces, joins, brings the old one
// back, and does it again with Maximum security on. Needs ffmpeg to make the videos and to look at them.
import { execFile, execFileSync } from 'node:child_process';
import { promisify } from 'node:util';
import { mkdirSync, readdirSync, readFileSync, existsSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { launch, readable, sleep, soon } from './drive.mjs';

const only = process.argv[3], part = (p) => !only || only === p;
const work = resolve(process.argv[2]), data = join(work, 'data'), vids = join(work, 'vids'), vault = join(work, 'vault');
for (const d of [data, vids, vault]) mkdirSync(d, { recursive: true });
const ff = (...a) => promisify(execFile)('ffmpeg', ['-v', 'error', '-y', ...a]);
const X264 = ['-c:v', 'libx264', '-preset', 'veryfast', '-pix_fmt', 'yuv420p', '-g', '25', '-keyint_min', '25', '-sc_threshold', '0', '-bf', '3', '-c:a', 'aac'];
const clip = (name, s, hz, ...more) => ff('-f', 'lavfi', '-i', `testsrc2=s=${s}:r=25:d=30`, '-f', 'lavfi', '-i', `sine=f=${hz}:r=48000:d=30`, ...X264, ...more, join(vids, name));
const clips = [clip('coast.mp4', '1280x720', 440)];
if (part('trim')) clips.push(clip('river.mp4', '1280x720', 660));
if (only === 'vault') clips.push(clip('coast clip.mp4', '640x360', 660)); // (so the new one needs another name; without a part the first one made it)
// One that can be cut at odd places only, like many real ones.
const ODD = [3.8, 7.8, 11.68, 15.68, 19.68]; if (part('join')) clips.push(clip('other.mp4', '640x360', 440, '-g', '1000', '-force_key_frames', ODD.join()));
// Held upright, the way phones store it.
if (part('join')) clips.push(clip('flat.mp4', '1280x720', 550).then(() => ff('-display_rotation', '90', '-i', join(vids, 'flat.mp4'), '-c', 'copy', join(vids, 'upright.mp4'))));
await Promise.all(clips); const START = readdirSync(vids).length;
const probe = (f, what, stream = 'v') => execFileSync('ffprobe', ['-v', 'error', '-select_streams', stream, '-show_entries', what, '-of', 'csv=p=0', join(vids, f)]).toString().trim();
const dur = (f) => Number(probe(f, 'format=duration'));
/** How far apart two moments are: 0 is the same picture, the next one in these videos is about 3. (ffmpeg takes the first one from that moment on, so ask for a little earlier.) */
const gray = (f, at) => execFileSync('ffmpeg', ['-v', 'error', '-ss', String(at), '-i', join(vids, f), '-vf', 'scale=160:90,format=gray', '-frames:v', '1', '-f', 'rawvideo', '-']);
const apart = (f, at, g, to) => { const [a, b] = [gray(f, at), gray(g, to)]; return a.length && a.length === b.length ? a.reduce((n, v, k) => n + Math.abs(v - b[k]), 0) / a.length : 99; };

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
/** The card has its picture. The preview and the thumbnails of every new video are made before it shows, so a slow PC needs its time. */
const covered = async (name) => {
  const t = Date.now(), there = `[...document.querySelectorAll('.hz-card')].some(c=>c.querySelector('.hz-name').textContent===${JSON.stringify(name)}&&c.querySelector('img'))`;
  const got = await h.until(there, 120000).then(() => true, () => false);
  check(`${name}: its card has a picture`, got, `after ${((Date.now() - t) / 1000).toFixed(1)} s; noted ${(await row(`${name}.mp4`))?.[21]}, still working ${await h.run(`return !!document.querySelector('.hz-job')`)}`);
};

try {
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.run(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"videos"}'); localStorage.setItem('hizou.sort','{"by":"name","desc":false,"seed":1}')`);
  await h.invoke('add_root', { path: vids });
  await h.remap();
  await h.until(`document.querySelectorAll('.hz-card').length === ${START} && !document.querySelector('.hz-job')`, 200000); await h.calm();
  const before = readFileSync(join(vids, 'coast.mp4'));

  if (part('trim')) {
  // The page, and playing in it
  await open('coast');
  await shot('1-open');
  check('nothing to save yet', await h.run(`return [...document.querySelectorAll('.hz-editor-bar .gz-btn')].every(b=>b.disabled)`));
  check('the player is not over the whole page', await has('.hz-cut-deck') && !(await h.invoke('tabs_open')).length);
  const now_ = async () => secs((await text('.hz-cut-time')).split(' / ')[0]);
  await button('Play what stays (Space)'); const went = await soon(async () => { const t = await now_(); return t > 0.5 && t; });
  check('it plays', went > 0.5 && went < 4, went);
  await h.key(' ', 'Space', 32); await sleep(500);
  const stopped = await text('.hz-cut-time'); await sleep(700);
  check('the space bar stops it', stopped === await text('.hz-cut-time'), stopped);

  // Trimming
  await drag('a', 0.2); await drag('b', 0.7);
  const [a, b] = [secs(await at(0)), secs(await at(1))];
  check('both handles landed near where they were dropped', Math.abs(a - 6) < 0.8 && Math.abs(b - 21) < 0.8, `${a} ${b}`);
  check('the first one is where a video can begin', Math.abs(a - Math.round(a)) < 0.05, a);
  await shot('2-trimmed');
  await h.run(`document.querySelector('.hz-cut-hand.a').focus()`); await h.key('ArrowRight', 'ArrowRight', 39); await h.calm();
  check('an arrow key moves it to the next place', Math.abs(secs(await at(0)) - a - 1) < 0.1, await at(0));
  await h.key('ArrowLeft', 'ArrowLeft', 37); await h.calm();
  check('and back', secs(await at(0)) === a);
  // Played from the beginning, it stops where the video will end.
  await h.run(`document.activeElement.blur()`);
  const l = await box('.hz-cut-line'), near = [l[0] + (l[2] * (b - 1)) / 30, l[1] + l[3] / 2];
  await mouse('mousePressed', near); await mouse('mouseReleased', near, 0); await h.calm();
  await h.key(' ', 'Space', 32); await soon(async () => (await now_()) > b - 0.3); await sleep(1500);
  check('playing stops at the end', Math.abs((await now_()) - b) < 0.3, await text('.hz-cut-time'));
  await button('Save as new clip');
  await said('The new video is saved.');
  check('a new clip is beside it', existsSync(join(vids, 'coast clip.mp4')), files());
  check('as long as it said', Math.abs(dur('coast clip.mp4') - (b - a)) < 0.15, dur('coast clip.mp4'));
  const off = apart('coast clip.mp4', 0, 'coast.mp4', a - 0.02);
  check('it begins with the picture that was shown', off < 1.5, off);
  check('the old video is untouched', readFileSync(join(vids, 'coast.mp4')).equals(before));
  await covered('coast clip');
  check('it is in the library with a cover', ((await row('coast clip.mp4'))[21] & 1) === 1);

  // Cutting out the middle, turning and no sound, in the old one's place
  await open('river');
  await button('Cut this part out'); await h.calm();
  const [c, d] = [secs(await at(0)), secs(await at(1))];
  check('it begins with a part in the middle', c > 8 && c < 12 && d > 18 && d < 22, `${c} ${d}`);
  await button('Turn'); await button('Remove sound'); await h.calm();
  await shot('3-middle');
  await button('Save this frame'); await said('beside the video');
  const frame = readdirSync(vids).find((f) => f.startsWith('river at'));
  check('the frame is a picture in full size', frame && probe(frame, 'stream=width,height') === '1280,720', frame);
  const river = await row('river.mp4');
  await button('Replace'); await said('in the Bin for 30 days');
  check('the middle is gone', Math.abs(dur('river.mp4') - (30 - (d - c))) < 0.2, dur('river.mp4'));
  check('the sound too', probe('river.mp4', 'stream=codec_name', 'a') === '');
  check('it is turned', /^-?90$/.test(probe('river.mp4', 'stream_side_data=rotation').replace(/,+$/, '')), probe('river.mp4', 'stream_side_data=rotation'));
  const now = await row('river.mp4');
  check('it is the same entry, upright now', now[1] === river[1] && now[12] === 720 && now[13] === 1280, `${now[12]}x${now[13]}`);
  const bin = await h.invoke('bin_list');
  check('the old one is in the Bin', bin.all.length === 1 && bin.all[0].video && bin.all[0].older, JSON.stringify(bin.all));
  await h.invoke('bin_restore', { keys: [bin.all[0].key] }); await h.invoke('scan'); await h.calm();
  check('and comes back beside it', Math.abs(dur('river (2).mp4') - 30) < 0.1, files());
  check('nothing is left over', !readdirSync(vids).some((f) => /part|tmp/i.test(f)) && !readdirSync(join(data, 'media', 'older')).length, files());

  }
  if (part('join')) {
  // One that lies on its side: the frame is the right way up.
  await open('upright'); await button('Save this frame'); await said('beside the video');
  const up = readdirSync(vids).find((f) => f.startsWith('upright at'));
  check('a frame of an upright video is upright', up && probe(up, 'stream=width,height') === '720,1280', up && probe(up, 'stream=width,height'));
  await drag('a', 0.5);
  await h.key('Escape', 'Escape', 27); await h.calm();
  check('leaving asks first', /Leave without saving/.test(await text('.hz-dialog')));
  await shot('4-leaving');
  await button('Go on cutting', '.hz-dialog'); await h.calm();
  check('a shutdown of Windows waits for a cut', !h.mayShutDown()); await h.until(`document.querySelector('.hz-dialog')?.textContent.includes('Close Hizou')`);
  await button('Go on cutting', '.hz-dialog'); await h.calm();
  await h.key('Escape', 'Escape', 27); await h.calm(); await button('Leave', '.hz-dialog'); await h.calm();
  check('and for nothing else', h.mayShutDown());
  check('and leaves', !(await has('.hz-cutter')));

  // Joining
  const select = (names) => h.run(`for (const n of ${JSON.stringify(names)}) { const c=[...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name').textContent===n); c.querySelector('.hz-pic').dispatchEvent(new MouseEvent('click',{bubbles:true,ctrlKey:true})); await new Promise(r=>setTimeout(r,120)); }`);
  await select(['coast', 'flat']); await button('Join', '.hz-picked'); await h.until(`[...document.querySelectorAll('.hz-join button')].some(b=>b.textContent.startsWith('Join')&&!b.disabled)`); await shot('5-join');
  await button('Join', '.hz-join'); await said('The new video is saved.');
  check('joined', Math.abs(dur('coast joined.mp4') - 60) < 0.4, dur('coast joined.mp4'));
  await h.run(`document.querySelector('.hz-picked') && [...document.querySelectorAll('.hz-picked button')].pop().click()`); await h.calm();
  await select(['coast', 'other']); await button('Join', '.hz-picked'); await h.until(`document.querySelector('.hz-join .hz-wrong')`);
  check('ones that do not fit are refused', /match/.test(await text('.hz-join .hz-wrong')), await text('.hz-join .hz-wrong'));
  await button('Cancel', '.hz-join'); await button('Done', '.hz-picked'); await h.calm();

  // Cut at an odd place: it lands exactly where the handle says.
  await open('other'); await drag('a', 0.14);
  const [odd, end] = [secs(await at(0)), secs(await at(1))];
  check('the handle goes to the nearest place that can be cut', Math.abs(odd - 3.8) < 0.011, odd);
  await h.until(`!document.querySelector('.hz-toast')`); await button('Save as new clip'); await said('The new video is saved.');
  const miss = apart('other clip.mp4', 0, 'other.mp4', odd - 0.02);
  check('and the cut lands there', miss < 1.5 && Math.abs(dur('other clip.mp4') - (end - odd)) < 0.15, `${miss}, ${dur('other clip.mp4')} s of ${end - odd}`);

  await covered('other clip');

  // The player is as it was: over the whole window, with sound.
  await h.invoke('play', { queue: [(await row('coast.mp4'))[0]], at: 0, from: 2, place: 'front' }); await h.plays('coast.mp4');
  await shot('6-player');
  await menu('flat', 'Trim and cut').catch(() => {}); await soon(() => has('.hz-cutter'), 3000); // (clicks don't reach the page now)
  await h.invoke('tab_close', { id: null }); await h.calm();
  if (await has('.hz-cutter')) { await h.key('Escape', 'Escape', 27); await h.calm(); }

  // F9 while one is open: it's out of sight at once.
  await open('coast'); await h.key('F9', 'F9', 120);
  check('F9 closes it', await soon(async () => !(await has('.hz-cutter')))); await h.calm();

  }
  if (part('vault')) {
  // With Maximum security on
  const WORD = 'moon rabbit 12';
  await h.invoke('gate_set', { old: '', new: WORD });
  await h.invoke('vault_confirm', { recovery: await h.invoke('vault_begin', { password: WORD }) }); await idle();
  await h.invoke('vault_folder', { path: vault });
  await h.invoke('vault_guard', { root: 1, guard: 2 }); await h.invoke('vault_encrypt'); await idle();
  await h.invoke('vault_remove_originals', { password: WORD, forGood: true }); await idle();
  check('only Hizou has them now', !existsSync(vids) || !readdirSync(vids).length, existsSync(vids) ? files() + ' ' + JSON.stringify((await h.invoke('vault_status')).last) : '');
  await h.reload(); await h.until(`document.querySelectorAll('.hz-card').length >= ${START}`, 30000); await h.calm();
  const n = (await rows()).length;
  await open('coast'); await shot('7-vault');
  await drag('b', 0.4); await button('Save as new clip'); await said('The new video is saved.');
  const secret = await row('coast clip (2).mp4');
  check('the new clip is only in the vault', secret && secret[23] === 2 && (await rows()).length === n + 1, JSON.stringify(secret));
  await h.until(`[...document.querySelectorAll('.hz-card')].some(c=>c.querySelector('.hz-name').textContent==='coast clip (2)'&&c.querySelector('img'))`, 60000).catch(() => {});
  const cover = await row('coast clip (2).mp4');
  check('it has a cover and a length', (cover[21] & 1) === 1 && cover[14] > 10 && cover[14] < 14, `${cover[21]} ${cover[14]}`);
  const walk = (dir) => readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)]));
  const bare = [...walk(vault), ...walk(join(data, 'media'))].filter((f) => { return readable(readFileSync(f)); });
  check('nothing of it can be read on the disk', !bare.length && (!existsSync(vids) || !readdirSync(vids).length), bare.join(', '));
  await open('coast'); await drag('a', 0.6); await button('Replace'); await said('in the Bin for 30 days');
  check('replaced inside the vault', (await h.invoke('bin_list')).all.some((x) => x.video && x.older && x.name === 'coast.mp4'));
  await shot('8-end');
  }
  // Until here only what was asked about.
  const errors = h.errors.filter((e) => !/vault\.localhost|media\.hizou/.test(e));
  check('no errors in the page', !errors.length, errors.join(' | '));
} catch (e) { console.log('FAIL', e.stack ?? e); await shot('failed').catch(() => {}); fails++; } finally { await h.close(); }
console.log(fails ? `${fails} failed` : 'all good');
process.exit(fails ? 1 : 0);
