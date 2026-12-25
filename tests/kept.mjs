// Edits that weren't saved when Windows shut down, on made-up files only: node tests/kept.mjs <empty work folder> [exe]
// Hizou is told of a shutdown as Windows does it, then ended from outside, and the next start has to offer the steps again:
// a picture, a cut, videos being joined, and a video that was being made. Needs ffmpeg and tests/edit-pics.py.
import { execFile, execFileSync } from 'node:child_process';
import { promisify } from 'node:util';
import { mkdirSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { launch, sleep, soon } from './drive.mjs';

const work = resolve(process.argv[2]), data = join(work, 'data'), pics = join(work, 'pics'), exe = process.argv[3];
for (const d of [data, pics]) mkdirSync(d, { recursive: true });
const py = (...a) => execFileSync('python', ['-I', resolve(import.meta.dirname, 'edit-pics.py'), ...a]).toString().trim();
py(pics);
const clip = (name, hz, size = '1280x720') => promisify(execFile)('ffmpeg', ['-v', 'error', '-y', '-f', 'lavfi', '-i', `testsrc2=s=${size}:r=25:d=30`, '-f', 'lavfi', '-i', `sine=f=${hz}:r=48000:d=30`, '-c:v', 'libx264', '-preset', 'veryfast', '-pix_fmt', 'yuv420p', '-g', '25', '-keyint_min', '25', '-sc_threshold', '0', '-c:a', 'aac', join(pics, name)]);
await Promise.all([clip('coast.mp4', 440), clip('river.mp4', 660), clip('field.mp4', 550, '640x360')]);
const START = readdirSync(pics).length;
const probe = (f, what, stream = 'v') => execFileSync('ffprobe', ['-v', 'error', '-select_streams', stream, '-show_entries', what, '-of', 'csv=p=0', join(pics, f)]).toString().trim();

let fails = 0, h;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const has = (sel) => h.run(`return !!document.querySelector(${JSON.stringify(sel)})`);
const text = (sel) => h.run(`return document.querySelector(${JSON.stringify(sel)})?.textContent ?? ''`);
const texts = (sel) => h.run(`return [...document.querySelectorAll(${JSON.stringify(sel)})].map((e) => e.textContent)`);
const button = async (t, within = 'body') => { await h.run(`const b=[...document.querySelectorAll(${JSON.stringify(within + ' button')})].find(b=>b.textContent.trim().startsWith(${JSON.stringify(t)})||b.title===${JSON.stringify(t)}||b.getAttribute('aria-label')===${JSON.stringify(t)}); if(!b) throw new Error('no button '+${JSON.stringify(t)}); if(b.disabled) throw new Error('button off: '+${JSON.stringify(t)}); b.click()`); await h.calm(); };
const card = (name) => `[...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name').textContent===${JSON.stringify(name)})`;
const slide = (n, v) => h.run(`const i=document.querySelectorAll('.hz-slider input')[${n}]; Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(i,'${v}'); i.dispatchEvent(new Event('input',{bubbles:true}))`).then(() => h.calm());
const menu = async (name, item) => { await h.run(`${card(name)}.querySelector('.hz-pic').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:400,clientY:300}))`); await h.until(`document.querySelector('.hz-menu')`); await button(item, '.hz-menu'); };
const view = async (t) => { await h.reload(`localStorage.setItem('hizou.view','{"t":"${t}"}')`); await h.until(`document.querySelector('.hz-card')`); await h.calm(); };
const ASKS = `[...document.querySelectorAll('.hz-dialog')].some((d)=>d.textContent.includes('Go on where you stopped?'))`;
const start = async () => { h = await launch(data, exe ? { exe } : {}); await h.until(`document.querySelector('.hz-side')`); await h.calm(); };
const asks = () => h.until(ASKS, 8000).then(() => true, () => false);
const silent = async () => { await sleep(1500); await h.calm(); return !(await h.run(`return ${ASKS}`)); };
/** What there was when Windows wasn't told to wait: the edit on the page, whether Hizou knew of it, and which of its windows was asked. */
const seen = async () => {
  const page = await h.run(`return JSON.stringify({ editor: !!document.querySelector('.hz-editor'), dialog: document.querySelector('.hz-dialog')?.textContent ?? '' })`).catch(String);
  const knew = await h.invoke('close_lock').then(() => 'Hizou knew of nothing', (e) => String(e?.message ?? e));
  const at = resolve(exe ?? 'src-tauri/target/release/hizou.exe').replaceAll("'", "''");
  const windows = execFileSync('powershell', ['-NoProfile', '-Command', `Get-Process hizou | Where-Object Path -eq '${at}' | ForEach-Object { "$($_.Id) $($_.MainWindowHandle) '$($_.MainWindowTitle)' $($_.Responding)" }`], { encoding: 'utf8' }).trim();
  return `     ${page} | ${knew} | ${windows}`;
};
/** Windows shuts down, Hizou has it wait, and somebody chooses "Shut down anyway": nothing more is asked of Hizou. */
const cutOff = async (waits = true) => {
  const may = h.mayShutDown();
  check(waits ? 'Windows is told to wait' : "Windows isn't held up", may !== waits);
  if (waits && may) console.log(await seen()); // (once in a full run on 2026-12-25, and never in 46 tries after it)
  h.mayShutDown(true); await h.close();
};
const cutter = async () => { await h.until(`document.querySelectorAll('.hz-cut-at b').length===2 && !document.querySelector('.hz-editor-wait')`); await h.calm(); };
const editor = async () => { await h.until(`document.querySelector('.hz-editor canvas.hz-editor-pic')?.width > 0`); await h.calm(); };
const edit = async (name) => {
  if (await has('.hz-viewer')) { await h.key('Escape', 'Escape', 27); await h.until(`!document.querySelector('.hz-viewer')`); await h.calm(); }
  await menu(name, 'Open'); await h.until(`document.querySelector('.hz-viewer-bar button[aria-label="Edit (E)"]')`); await h.calm();
  await button('Edit (E)', '.hz-viewer-bar'); await editor();
};
const canvas = () => h.run(`const c=document.querySelector('.hz-editor-pic'); return c.width+'x'+c.height`);

try {
  h = await launch(data, exe ? { exe } : {});
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.run(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"images"}'); localStorage.setItem('hizou.sort','{"by":"name","desc":false,"seed":1}')`);
  await h.invoke('add_root', { path: pics }); await h.remap();
  await h.until(`document.querySelector('.hz-card') && !document.querySelector('.hz-job')`, 200000); await h.calm();
  check('nothing to ask about at first', await silent());

  // A picture: turned, cropped to a square, brighter, with a word on it
  const was = py('--size', join(pics, 'sea.jpg'));
  await edit('sea');
  await button('Turn right (R)', '.hz-editor'); await button('Square', '.hz-editor');
  await button('Light and colour', '.hz-editor'); await slide(0, 40); await slide(3, -20);
  await button('Draw', '.hz-editor');
  const p = JSON.parse(await h.run(`const b=document.querySelector('.hz-editor-pic').getBoundingClientRect(); return JSON.stringify([b.x,b.y,b.width,b.height])`));
  for (const [type, k] of [['mousePressed', 0.2], ['mouseMoved', 0.5], ['mouseMoved', 0.8], ['mouseReleased', 0.8]]) await h.send('Input.dispatchMouseEvent', { type, x: p[0] + p[2] * k, y: p[1] + p[3] * 0.5, button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: 1 });
  await h.calm();
  const drawn = await canvas(), strokes = await h.run(`return document.querySelectorAll('.hz-marks-svg [data-mark]').length`);
  check('a stroke is drawn', strokes > 0);
  // (the very last step a moment before)
  await cutOff();

  await start();
  check('the next start asks', await asks());
  check('with its name', (await text('.hz-dialog')).includes('Your changes to sea'), await text('.hz-dialog'));
  await h.shot(join(work, '1-asks.png'));
  check('the picture itself is as it was', py('--size', join(pics, 'sea.jpg')) === was);
  await h.key('Escape', 'Escape', 27); await h.calm(); check('Esc is not now', !(await has('.hz-dialog')) && !(await has('.hz-editor')));
  await h.close(); await start();
  check('and it asks again the next time', await asks());
  await button('Go on', '.hz-dialog'); await editor();
  check('the turn and the crop are back', (await canvas()) !== '' && (await h.run(`return document.querySelector('.hz-editor-name').textContent`)) === 'sea');
  await button('Light and colour', '.hz-editor');
  check('the values are back', (await texts('.hz-slider-value')).join() === '+40,0,0,-20', (await texts('.hz-slider-value')).join());
  await button('Draw', '.hz-editor');
  check('the drawing is back', (await h.run(`return document.querySelectorAll('.hz-marks-svg [data-mark]').length`)) === strokes && (await canvas()) === drawn, `${await canvas()} of ${drawn}`);
  await h.shot(join(work, '2-goes-on.png'));
  await button('Save', '.hz-editor'); await h.until(`!document.querySelector('.hz-editor')`, 30000); await h.calm();
  const [w, high] = py('--size', join(pics, 'sea.jpg')).split('x').map(Number);
  check('and it can be saved', w === high, `${was} -> ${w}x${high}`);
  await h.close(); await start();
  check('once it is saved nobody asks', await silent());

  // Leaving on purpose is leaving, as ever.
  await edit('plant'); await button('Turn right (R)', '.hz-editor'); await sleep(600);
  await h.key('Escape', 'Escape', 27); await h.calm(); await button('Leave', '.hz-editor');
  await edit('plant'); await button('Turn right (R)', '.hz-editor'); await button('Undo (Ctrl+Z)', '.hz-editor'); await sleep(600);
  await cutOff(false); await start();
  check('what was left or undone is gone', await silent());
  await edit('plant'); await button('Turn right (R)', '.hz-editor'); await sleep(600);
  execFileSync('powershell', ['-NoProfile', '-Command', `(Get-Process -Id ${h.app.pid}).CloseMainWindow() | Out-Null`]);
  await h.until(`document.querySelector('.hz-editor [role=dialog]')`);
  const gone = new Promise((r) => h.app.once('exit', r)); await button('Close Hizou').catch(() => {}); await Promise.race([gone, sleep(15000)]); await h.close();
  await start(); check('closing Hizou without saving is too', await silent());

  // One that's thrown away
  await edit('plant'); await button('Flip sideways (H)', '.hz-editor'); await cutOff();
  await start(); check('a flip is asked about', await asks()); await button('Discard them', '.hz-dialog');
  check('thrown away: no more questions', await silent()); await h.close();

  // A cut: both handles, turned, without sound
  await start(); await view('videos');
  await menu('coast', 'Trim and cut'); await cutter();
  for (const n of [0, 0, 0]) await button('Begins at: one place later', '.hz-cutter');
  for (const n of [0, 0]) await button('Ends at: one place earlier', '.hz-cutter');
  await button('Turn', '.hz-cut-tools'); await button('Remove sound', '.hz-cut-tools'); await h.calm();
  const [ends, tools] = [(await texts('.hz-cut-at b')).join(), (await texts('.hz-cut-tools button')).join()];
  await cutOff();
  await start(); check('a cut is asked about', await asks(), await text('.hz-dialog'));
  await button('Go on', '.hz-dialog'); await cutter();
  check('the handles are where they were', (await texts('.hz-cut-at b')).join() === ends, `${(await texts('.hz-cut-at b')).join()} of ${ends}`);
  check('turned, and without sound', (await texts('.hz-cut-tools button')).join() === tools && /Turn \(90/.test(tools) && /Sound removed/.test(tools), tools);
  check('the player has them too', await soon(async () => Number(await h.mpv('get_property', 'video-rotate')) === 90 && (await h.mpv('get_property', 'mute')) === true, 5000));
  await h.photo(join(work, '3-cut.png'));
  await button('Save as new clip'); await h.until(`document.querySelector('.hz-toast')?.textContent.includes('The new video is saved')`, 60000); await h.calm();
  const [a, b] = ends.split(',').map((t) => t.split(':').reduce((n, x) => n * 60 + Number(x), 0));
  check('and the new video is what was chosen', Math.abs(Number(probe('coast clip.mp4', 'format=duration')) - (b - a)) < 0.2 && probe('coast clip.mp4', 'stream=codec_name', 'a') === '', probe('coast clip.mp4', 'format=duration'));
  await h.close(); await start(); check('once it is made nobody asks', await silent());

  // One that has to be made again, cut off in the middle of that
  await menu('river', 'Trim and cut'); await cutter(); await button('Speed', '.hz-cut-tools'); await h.run(`[...document.querySelectorAll('.hz-cutter [role=radio]')].find((b)=>/0[.,]5|1[/]2|½/.test(b.textContent)).click()`); await h.calm();
  const pace = (await texts('.hz-cut-tools button')).join();
  await button('Save as new clip'); await h.until(`!document.querySelector('.hz-cutter')`, 60000);
  const busy = (await h.invoke('vault_status')).running; await h.close();
  check('it was still being made', !!busy);
  await start(); check('a video that was being made is asked about', await asks()); await button('Go on', '.hz-dialog'); await cutter();
  check('its speed is back', (await texts('.hz-cut-tools button')).join() === pace, pace);
  await h.key('Escape', 'Escape', 27); await h.calm(); await button('Leave', '.hz-dialog');

  // Joining ones that don't match, in another order
  const pick = (names) => h.run(`for (const n of ${JSON.stringify(names)}) { [...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name').textContent===n).querySelector('.hz-pic').dispatchEvent(new MouseEvent('click',{bubbles:true,ctrlKey:true})); await new Promise(r=>setTimeout(r,60)); }`);
  await pick(['coast', 'field', 'river']); await button('Join', '.hz-picked'); await h.until(`document.querySelector('.hz-join .hz-wrong')`);
  await h.run(`document.querySelectorAll('.hz-join .hz-check input')[1].click()`); await h.calm(); await button('Move river up', '.hz-join'); await h.until(`document.querySelector('.hz-join .hz-wrong')`);
  const order = (await texts('.hz-join li span')).join(); await sleep(600);
  await cutOff(false); await start();
  check('joining is asked about', await asks(), await text('.hz-dialog'));
  await h.shot(join(work, '4-join.png'));
  await button('Go on', '.hz-dialog'); await h.until(`document.querySelector('.hz-join .hz-wrong')`);
  check('in the same order, to be made again', (await texts('.hz-join li span')).join() === order && /coast,river,field/.test(order) && (await h.run(`return document.querySelectorAll('.hz-join .hz-check input')[1].checked`)), order);
  await h.run(`document.querySelector('.hz-scrim').dispatchEvent(new MouseEvent('mousedown',{bubbles:true}))`); await h.calm(); // (a click beside it)
  check('it is closed', !(await has('.hz-join'))); await h.close();
  await start(); check('closing that window is leaving it', await silent());

  // Behind a password: not a word at the gates
  await view('images'); await edit('plant'); await button('Flip upside down (V)', '.hz-editor'); await sleep(600);
  await h.invoke('gate_set', { old: '', new: 'moon rabbit' }); await cutOff();
  h = await launch(data, exe ? { exe } : {}); await h.until(`document.querySelector('.wl')`);
  check('at shut gates nobody asks', await silent() && !(await text('body')).includes('plant'));
  check('and nothing tells', await h.invoke('kept_edit').then(() => false, () => true));
  await h.run(`const i=document.querySelector('#wl-field'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(i,'moon rabbit'); i.dispatchEvent(new Event('input',{bubbles:true})); i.form.requestSubmit()`);
  check('behind them it does', await asks());
  check('no errors on the page', h.errors.length === 0, h.errors.join(' | '));
} catch (e) { console.log('FAIL', e.message); fails++; await h.shot(join(work, 'failed.png')).catch(() => {}); }
await h.close();
console.log(fails ? `${fails} failed` : 'all good');
process.exit(fails ? 1 : 0);
