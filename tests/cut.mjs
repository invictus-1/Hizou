// Cutting videos on the PC, on made-up ones only: node tests/cut.mjs <empty work folder>
// Trims, cuts out the middle, turns, removes the sound, saves a frame, replaces, joins, brings the old one
// back, and does it again with Maximum security on. Needs ffmpeg to make the videos and to look at them.
import { execFileSync } from 'node:child_process';
import { mkdirSync, readdirSync, readFileSync, existsSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { launch, sleep } from './drive.mjs';

const work = resolve(process.argv[2]), data = join(work, 'data'), vids = join(work, 'vids'), vault = join(work, 'vault');
for (const d of [data, vids, vault]) mkdirSync(d, { recursive: true });
const ff = (...a) => execFileSync('ffmpeg', ['-v', 'error', '-y', ...a]);
const X264 = ['-c:v', 'libx264', '-preset', 'veryfast', '-pix_fmt', 'yuv420p', '-g', '25', '-bf', '3', '-c:a', 'aac'];
const clip = (name, s, hz, ...more) => ff('-f', 'lavfi', '-i', `testsrc2=s=${s}:r=25:d=30`, '-f', 'lavfi', '-i', `sine=f=${hz}:r=48000:d=30`, ...X264, ...more, join(vids, name));
clip('coast.mp4', '1280x720', 440); clip('river.mp4', '1280x720', 660); clip('other.mp4', '640x360', 440);
// Held upright, the way phones store it.
clip('flat.mp4', '1280x720', 550); ff('-display_rotation', '90', '-i', join(vids, 'flat.mp4'), '-c', 'copy', join(vids, 'upright.mp4'));
const probe = (f, what, stream = 'v') => execFileSync('ffprobe', ['-v', 'error', '-select_streams', stream, '-show_entries', what, '-of', 'csv=p=0', join(vids, f)]).toString().trim();
const dur = (f) => Number(probe(f, 'format=duration'));

let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const h = await launch(data);
const shot = (n) => execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', 'tests/window-shot.ps1', '-ProcessId', String(h.app.pid), '-Out', join(work, n + '.png')]);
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
  await mouse('mouseReleased', [x, y], 0); await sleep(700);
};
const at = (n) => h.run(`return document.querySelectorAll('.hz-cut-at b')[${n}].textContent`);
const secs = (t) => t.split(':').reduce((a, x) => a * 60 + Number(x), 0);
const rows = () => h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).rows`);
const row = async (name) => (await rows()).find((r) => r[5] === name);
const idle = async (ms = 120000) => { await sleep(300); for (const t = Date.now(); Date.now() - t < ms; await sleep(200)) if (!(await h.invoke('vault_status')).running) { await sleep(400); return; } throw new Error('A job took too long'); };
/** Right-click, as a person would. */
const menu = async (name, item) => { await h.run(`[...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name').textContent===${JSON.stringify(name)}).querySelector('.hz-pic').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:400,clientY:300}))`); await h.until(`document.querySelector('.hz-menu')`); await button(item, '.hz-menu'); };
const open = async (name) => { await menu(name, 'Trim and cut'); await h.until(`document.querySelectorAll('.hz-cut-at b').length===2 && !document.querySelector('.hz-editor-wait')`); await sleep(900); };
const said = async (what, ms = 60000) => { await h.until(`document.querySelector('.hz-toast')?.textContent.includes(${JSON.stringify(what)})`, ms); await sleep(800); };
const files = () => readdirSync(vids).sort().join(', ');

try {
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.run(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"videos"}'); localStorage.setItem('hizou.sort','{"by":"name","desc":false,"seed":1}')`);
  await h.invoke('add_root', { path: vids });
  await h.run(`setTimeout(() => window.__TAURI_INTERNALS__.invoke('remap'), 50)`);
  await h.until(`document.querySelectorAll('.hz-card').length === 5 && !document.querySelector('.hz-job')`, 90000); await sleep(1500);
  const before = readFileSync(join(vids, 'coast.mp4'));

  // The page, and playing in it
  await open('coast');
  shot('1-open');
  check('nothing to save yet', await h.run(`return [...document.querySelectorAll('.hz-editor-bar .gz-btn')].every(b=>b.disabled)`));
  check('the player is not over the whole page', await has('.hz-cut-deck') && !(await h.invoke('tabs_open')).length);
  await button('Play what stays (Space)'); await sleep(1500);
  const went = secs((await text('.hz-cut-time')).split(' / ')[0]);
  check('it plays', went > 0.5 && went < 4, went);
  await h.key(' ', 'Space', 32); await sleep(300);
  const stopped = await text('.hz-cut-time'); await sleep(500);
  check('the space bar stops it', stopped === await text('.hz-cut-time'), stopped);

  // Trimming
  await drag('a', 0.2); await drag('b', 0.7);
  const [a, b] = [secs(await at(0)), secs(await at(1))];
  check('both handles landed near where they were dropped', Math.abs(a - 6) < 0.8 && Math.abs(b - 21) < 0.8, `${a} ${b}`);
  check('the first one is where a video can begin', Math.abs(a - Math.round(a)) < 0.05, a);
  shot('2-trimmed');
  await h.run(`document.querySelector('.hz-cut-hand.a').focus()`); await h.key('ArrowRight', 'ArrowRight', 39); await sleep(600);
  check('an arrow key moves it to the next place', Math.abs(secs(await at(0)) - a - 1) < 0.1, await at(0));
  await h.key('ArrowLeft', 'ArrowLeft', 37); await sleep(600);
  check('and back', secs(await at(0)) === a);
  // Played from the beginning, it stops where the video will end.
  await h.run(`document.activeElement.blur()`);
  const l = await box('.hz-cut-line'), near = [l[0] + (l[2] * (b - 1)) / 30, l[1] + l[3] / 2];
  await mouse('mousePressed', near); await mouse('mouseReleased', near, 0); await sleep(500);
  await h.key(' ', 'Space', 32); await sleep(2500);
  check('playing stops at the end', Math.abs(secs((await text('.hz-cut-time')).split(' / ')[0]) - b) < 0.3, await text('.hz-cut-time'));
  await button('Save as new clip');
  await said('The new video is saved.');
  check('a new clip is beside it', existsSync(join(vids, 'coast clip.mp4')), files());
  check('as long as it said', Math.abs(dur('coast clip.mp4') - (b - a)) < 0.15, dur('coast clip.mp4'));
  check('the old video is untouched', readFileSync(join(vids, 'coast.mp4')).equals(before));
  await h.until(`[...document.querySelectorAll('.hz-card')].some(c=>c.querySelector('.hz-name').textContent==='coast clip'&&c.querySelector('img'))`, 30000);
  check('it is in the library with a cover', ((await row('coast clip.mp4'))[21] & 1) === 1);

  // Cutting out the middle, turning and no sound, in the old one's place
  await open('river');
  await button('Cut this part out'); await sleep(900);
  const [c, d] = [secs(await at(0)), secs(await at(1))];
  check('it begins with a part in the middle', c > 8 && c < 12 && d > 18 && d < 22, `${c} ${d}`);
  await button('Turn'); await button('Remove sound'); await sleep(700);
  shot('3-middle');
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
  await h.invoke('bin_restore', { keys: [bin.all[0].key] }); await h.invoke('scan'); await sleep(500);
  check('and comes back beside it', Math.abs(dur('river (2).mp4') - 30) < 0.1, files());
  check('nothing is left over', !readdirSync(vids).some((f) => /part|tmp/i.test(f)) && !readdirSync(join(data, 'media', 'older')).length, files());

  // One that lies on its side: the frame is the right way up.
  await open('upright'); await button('Save this frame'); await said('beside the video');
  const up = readdirSync(vids).find((f) => f.startsWith('upright at'));
  check('a frame of an upright video is upright', up && probe(up, 'stream=width,height') === '720,1280', up && probe(up, 'stream=width,height'));
  await drag('a', 0.5);
  await h.key('Escape', 'Escape', 27); await sleep(400);
  check('leaving asks first', /Leave without saving/.test(await text('.hz-dialog')));
  shot('4-leaving');
  await button('Leave', '.hz-dialog'); await sleep(500);
  check('and leaves', !(await has('.hz-cutter')));

  // Joining
  const select = (names) => h.run(`for (const n of ${JSON.stringify(names)}) { const c=[...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name').textContent===n); c.querySelector('.hz-pic').dispatchEvent(new MouseEvent('click',{bubbles:true,ctrlKey:true})); await new Promise(r=>setTimeout(r,120)); }`);
  await select(['coast', 'flat']); await button('Join', '.hz-picked'); await h.until(`[...document.querySelectorAll('.hz-join button')].some(b=>b.textContent.startsWith('Join')&&!b.disabled)`); shot('5-join');
  await button('Join', '.hz-join'); await said('The new video is saved.');
  check('joined', Math.abs(dur('coast joined.mp4') - 60) < 0.4, dur('coast joined.mp4'));
  await h.run(`document.querySelector('.hz-picked') && [...document.querySelectorAll('.hz-picked button')].pop().click()`); await sleep(300);
  await select(['coast', 'other']); await button('Join', '.hz-picked'); await h.until(`document.querySelector('.hz-join .hz-wrong')`);
  check('ones that do not fit are refused', /match/.test(await text('.hz-join .hz-wrong')), await text('.hz-join .hz-wrong'));
  await button('Cancel', '.hz-join'); await button('Done', '.hz-picked'); await sleep(300);

  // The player is as it was: over the whole window, with sound.
  await h.invoke('play', { queue: [(await row('coast.mp4'))[0]], at: 0, from: 2, place: 'front' }); await sleep(1500);
  shot('6-player');
  await open('flat').catch(() => {}); // (clicks don't reach the page now)
  await h.invoke('tab_close', { id: null }); await sleep(500);
  if (await has('.hz-cutter')) { await h.key('Escape', 'Escape', 27); await sleep(500); }

  // F9 while one is open: it's out of sight at once.
  await open('coast'); await h.key('F9', 'F9', 120); await sleep(900);
  check('F9 closes it', !(await has('.hz-cutter')));

  // With Maximum security on
  const WORD = 'moon rabbit 12';
  await h.invoke('gate_set', { old: '', new: WORD });
  await h.invoke('vault_confirm', { recovery: await h.invoke('vault_begin', { password: WORD }) }); await idle();
  await h.invoke('vault_folder', { path: vault });
  await h.invoke('vault_guard', { root: 1, guard: 2 }); await h.invoke('vault_encrypt'); await idle();
  await h.invoke('vault_remove_originals', { password: WORD, forGood: true }); await idle();
  check('only Hizou has them now', !existsSync(vids) || !readdirSync(vids).length, existsSync(vids) ? files() : '');
  await h.run(`setTimeout(()=>location.reload(),50)`); await sleep(1500); await h.until(`document.querySelectorAll('.hz-card').length >= 5`, 30000); await sleep(1500);
  const n = (await rows()).length;
  await open('coast'); shot('7-vault');
  await drag('b', 0.4); await button('Save as new clip'); await said('The new video is saved.');
  const secret = await row('coast clip (2).mp4');
  check('the new clip is only in the vault', secret && secret[23] === 2 && (await rows()).length === n + 1, JSON.stringify(secret));
  await h.until(`[...document.querySelectorAll('.hz-card')].some(c=>c.querySelector('.hz-name').textContent==='coast clip (2)'&&c.querySelector('img'))`, 60000).catch(() => {});
  const cover = await row('coast clip (2).mp4');
  check('it has a cover and a length', (cover[21] & 1) === 1 && cover[14] > 10 && cover[14] < 14, `${cover[21]} ${cover[14]}`);
  const walk = (dir) => readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)]));
  const bare = [...walk(vault), ...walk(join(data, 'media'))].filter((f) => { const b = readFileSync(f); return b.includes('ftypisom') || b.includes('JFIF') || b.includes('WEBVTT') || b.includes('ftypmp42'); });
  check('nothing of it can be read on the disk', !bare.length && (!existsSync(vids) || !readdirSync(vids).length), bare.join(', '));
  await open('coast'); await drag('a', 0.6); await button('Replace'); await said('in the Bin for 30 days');
  check('replaced inside the vault', (await h.invoke('bin_list')).all.some((x) => x.video && x.older && x.name === 'coast.mp4'));
  shot('8-end');
  // Until here only what was asked about.
  const errors = h.errors.filter((e) => !/vault\.localhost|media\.hizou/.test(e));
  check('no errors in the page', !errors.length, errors.join(' | '));
} catch (e) { console.log('FAIL', e.stack ?? e); shot('failed'); fails++; } finally { await h.close(); }
console.log(fails ? `${fails} failed` : 'all good');
process.exit(fails ? 1 : 0);
