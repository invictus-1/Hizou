// Editing pictures on the PC, on made-up ones only: node tests/edit.mjs <empty work folder>
// Turns, crops, brightens and draws on a picture, saves it, brings the old one back, saves a BMP as
// a JPEG, and leaves without saving. Pictures are made by tests/edit-pics.py.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { launch, sleep, soon } from './drive.mjs';
const work = resolve(process.argv[2]);
const data = work + '/data', pics = resolve(work, 'pics');
mkdirSync(data, { recursive: true }); mkdirSync(pics, { recursive: true });
execFileSync('python', ['-I', resolve(import.meta.dirname, 'edit-pics.py'), pics]);
const size = (f) => execFileSync('python', ['-I', resolve(import.meta.dirname, 'edit-pics.py'), '--size', resolve(pics, f)]).toString().trim();
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const h = await launch(data);
const has = (sel) => h.run(`return !!document.querySelector(${JSON.stringify(sel)})`);
const spot = async (n) => JSON.parse(await h.run(`const p=[...document.querySelectorAll('.hz-card')].find(c=>c.querySelector('.hz-name').textContent===${JSON.stringify(n)}).querySelector(".hz-pic"); p.scrollIntoView({block:"nearest"}); await new Promise(requestAnimationFrame); const c=p.getBoundingClientRect(); return JSON.stringify([c.x+c.width/2,c.y+c.height/2])`));
const mouse = async (type, [x, y], buttons = 1) => h.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons, clickCount: 1 });
const press = async (at, clickCount = 1) => { for (const type of ['mousePressed', 'mouseReleased']) await h.send('Input.dispatchMouseEvent', { type, x: at[0], y: at[1], button: 'left', buttons: 1, clickCount }); };
const button = (t, within = 'body') => h.run(`const b=[...document.querySelectorAll(${JSON.stringify(within + ' button')})].find(b=>b.textContent.trim()===${JSON.stringify(t)}||b.title===${JSON.stringify(t)}||b.getAttribute('aria-label')===${JSON.stringify(t)}); if(!b) throw new Error('no button '+${JSON.stringify(t)}); if(b.disabled) throw new Error('button off: '+${JSON.stringify(t)}); b.click()`);
const idOf = (name) => h.run(`const l=await window.__TAURI_INTERNALS__.invoke('library'); return l.rows.find(r=>r[5]===${JSON.stringify(name)})?.[0]`);
// (first the card has to stand still: on a busy PC the wall still moves, and the click went beside it)
const still = async (name) => { for (let was = '', i = 0; i < 50; i++) { const at = await spot(name); if (String(at) === was) return at; was = String(at); await sleep(200); } throw new Error('the wall never stands still'); };
const open = async (name) => { const at = await still(name); await press(at); await sleep(120); await press(at, 2); await h.until(`document.querySelector('.hz-viewer-name')?.textContent===${JSON.stringify(name.replace(/\.[^.]+$/, ''))} || document.querySelector('.hz-viewer-name')?.textContent===${JSON.stringify(name)}`); };
const editorReady = () => h.until(`document.querySelector('.hz-editor canvas.hz-editor-pic')?.width > 0`);
try {
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.run(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"images"}'); localStorage.setItem('hizou.sort','{"by":"name","desc":false,"seed":1}')`);
  await h.invoke('add_root', { path: pics });
  await h.remap();
  await h.until(`document.querySelectorAll('.hz-card').length >= 4 && !document.querySelector('.hz-job')`, 200000); await h.calm();
  const names = await h.run(`return [...document.querySelectorAll('.hz-card .hz-name')].map(n=>n.textContent)`);
  console.log('pictures:', names.join(', '));
  const sea = await idOf('sea.jpg');

  // A moving picture has no Edit button.
  await open(names.find((n) => n.startsWith('wave')));
  check('a GIF has no Edit button', !(await has('.hz-viewer-bar button[aria-label="Edit (E)"]')));
  await h.key('Escape', 'Escape', 27); await h.calm();

  // Turn, crop to a square, brighten and draw, then save.
  const before = size('sea.jpg');
  await open(names.find((n) => n.startsWith('sea')));
  check('a JPEG has an Edit button', await has('.hz-viewer-bar button[aria-label="Edit (E)"]'));
  await h.key('e', 'KeyE', 69);
  await editorReady();
  check('E opens the editor', await has('.hz-editor'));
  await h.shot(work + '/1-editor.png');
  await button('Turn right (R)', '.hz-editor');
  await button('Square', '.hz-editor'); await h.calm();
  await h.shot(work + '/2-crop.png');
  await button('Light and colour', '.hz-editor'); await h.calm();
  await h.run(`const i=document.querySelector('.hz-slider input'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(i,'40'); i.dispatchEvent(new Event('input',{bubbles:true}))`);
  await h.calm();
  check('the brightness shows', (await h.run(`return document.querySelector('.hz-slider-value').textContent`)) === '+40');
  await h.shot(work + '/3-light.png');
  await button('Draw', '.hz-editor'); await h.calm();
  const r = JSON.parse(await h.run(`const b=document.querySelector('.hz-editor-pic').getBoundingClientRect(); return JSON.stringify([b.x,b.y,b.width,b.height])`));
  const from = [r[0] + r[2] * 0.2, r[1] + r[3] * 0.3], to = [r[0] + r[2] * 0.8, r[1] + r[3] * 0.7];
  await mouse('mousePressed', from);
  for (let k = 1; k <= 12; k++) await mouse('mouseMoved', [from[0] + (to[0] - from[0]) * k / 12, from[1] + (to[1] - from[1]) * Math.sin(k / 4) ]);
  await mouse('mouseReleased', to, 0); await h.calm();
  check('a pen stroke is drawn', (await h.run(`return document.querySelectorAll('.hz-marks-svg [data-mark]').length`)) > 0);
  await h.shot(work + '/4-draw.png');
  await h.key('z', 'KeyZ', 90, 2); await h.calm();
  check('Ctrl+Z takes the stroke back', (await h.run(`return document.querySelectorAll('.hz-marks-svg [data-mark]').length`)) === 0);
  await h.key('y', 'KeyY', 89, 2); await h.calm();
  check('Ctrl+Y puts it back', (await h.run(`return document.querySelectorAll('.hz-marks-svg [data-mark]').length`)) > 0);
  await button('Save', '.hz-editor');
  await h.until(`!document.querySelector('.hz-editor')`, 30000); await h.calm();
  const after = size('sea.jpg');
  const [w, hh] = after.split('x').map(Number);
  check('saved as a square', w === hh && after !== before, `${before} -> ${after}`);
  check('the viewer shows the new one', await h.run(`const i=document.querySelector('.hz-page img'); await i.decode(); return i.naturalWidth===i.naturalHeight`));
  const older = await h.invoke('edit_older', { id: sea });
  check('the old one is kept', older.length === 1, JSON.stringify(older));
  check('nothing else in the folder', readdirSync(pics).length === 4, readdirSync(pics).join(', '));
  await h.key('Escape', 'Escape', 27); await h.calm();

  // Its details show the earlier version; bringing it back swaps them.
  await press(await spot(names.find((n) => n.startsWith('sea')))); await h.calm();
  await h.until(`document.querySelector('.hz-older img')`);
  await h.run(`document.querySelector('.hz-older').scrollIntoView()`); await h.calm();
  await h.shot(work + '/5-earlier.png');
  await button('Bring back', '.hz-older');
  await h.until(`!document.querySelector('.hz-older button:disabled')`, 20000); await h.calm();
  check('bringing back puts the old one in place', size('sea.jpg') === before, size('sea.jpg'));
  check('and keeps the edited one', (await h.invoke('edit_older', { id: sea })).length === 1);
  await h.run(`document.querySelector('.hz-details-head button').click()`); await h.calm();

  // A BMP comes back as a JPEG beside nothing.
  await open(names.find((n) => n.startsWith('old')));
  await h.key('e', 'KeyE', 69); await editorReady();
  await button('Flip sideways (H)', '.hz-editor');
  await h.key('s', 'KeyS', 83, 2);
  await h.until(`!document.querySelector('.hz-editor')`, 30000); await h.calm();
  check('a BMP is saved as a JPEG', existsSync(resolve(pics, 'old.jpg')) && !existsSync(resolve(pics, 'old.bmp')), readdirSync(pics).join(', '));
  await h.key('Escape', 'Escape', 27); await h.calm();

  const red = (c) => c[0] > 180 && c[1] < 110 && c[2] < 110, sky = (c) => Math.abs(c[0] - 210) < 30 && Math.abs(c[1] - 130) < 30 && Math.abs(c[2] - 100) < 30;
  // The brush eraser rubs out part of a stroke and leaves the photo; the other one takes a whole mark.
  await open(names.find((n) => n.startsWith('old')));
  await h.key('e', 'KeyE', 69); await editorReady();
  // A little light first: the brush must still show the photo with its colours changed.
  await button('Light and colour', '.hz-editor'); await h.calm();
  await h.run(`const i=document.querySelector('.hz-slider input'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(i,'10'); i.dispatchEvent(new Event('input',{bubbles:true}))`);
  await button('Draw', '.hz-editor'); await button('Large', '.hz-editor');
  const q = JSON.parse(await h.run(`const b=document.querySelector('.hz-editor-pic').getBoundingClientRect(); return JSON.stringify([b.x,b.y,b.width,b.height])`));
  const at = (fx, fy) => [q[0] + q[2] * fx, q[1] + q[3] * fy];
  const stroke = async (a, b) => { await mouse('mousePressed', a); for (let k = 1; k <= 10; k++) await mouse('mouseMoved', [a[0] + (b[0] - a[0]) * k / 10, a[1] + (b[1] - a[1]) * k / 10]); await mouse('mouseReleased', b, 0); await h.calm(); };
  await stroke(at(0.1, 0.4), at(0.9, 0.4));
  await stroke(at(0.1, 0.2), at(0.9, 0.2));
  await button('Eraser', '.hz-editor');
  check('the eraser starts as a brush', (await h.run(`return document.querySelector('.hz-eraser [aria-checked=true]')?.textContent`)) === 'Brush');
  await button('Medium', '.hz-editor');
  await stroke(at(0.4, 0.3), at(0.4, 0.5));
  check('the brush leaves a rubbed-out stroke', (await h.run(`return document.querySelectorAll('.hz-marks-svg [data-rub]').length`)) === 1);
  await mouse('mouseMoved', at(0.9, 0.9)); await h.calm();
  await h.shot(work + '/7-rub.png');
  const win = JSON.parse(await h.run(`return JSON.stringify([innerWidth, innerHeight])`));
  const onScreen = (pt) => execFileSync('python', ['-I', resolve(import.meta.dirname, 'edit-pics.py'), '--pixel', work + '/7-rub.png', pt[0] / win[0], pt[1] / win[1]]).toString().trim().split(' ').map(Number);
  check('on screen, the rubbed spot shows the photo', !red(onScreen(at(0.4, 0.4))), String(onScreen(at(0.4, 0.4))));
  check('on screen, the rest of the stroke stays', red(onScreen(at(0.25, 0.4))), String(onScreen(at(0.25, 0.4))));
  await button('Whole mark', '.hz-editor');
  await mouse('mouseMoved', at(0.55, 0.2)); await press(at(0.55, 0.2)); await h.calm();
  check('whole mark takes the top stroke away', (await h.run(`return document.querySelectorAll('.hz-marks-svg g[data-mark]').length`)) === 1);
  await press(at(0.4, 0.4)); await h.calm();
  check('a rubbed-out spot can\'t be tapped through', (await h.run(`return document.querySelectorAll('.hz-marks-svg g[data-mark]').length`)) === 1);
  await h.key('s', 'KeyS', 83, 2);
  await h.until(`!document.querySelector('.hz-editor')`, 30000); await h.calm();
  const px = (fx, fy) => execFileSync('python', ['-I', resolve(import.meta.dirname, 'edit-pics.py'), '--pixel', resolve(pics, 'old.jpg'), fx, fy]).toString().trim().split(' ').map(Number);
  check('saved: the stroke is there', red(px(0.25, 0.4)), String(px(0.25, 0.4)));
  check('saved: rubbed out, the photo shows', sky(px(0.4, 0.4)), String(px(0.4, 0.4)));
  check('saved: the stroke taken away is gone', sky(px(0.55, 0.2)), String(px(0.55, 0.2)));
  await h.key('Escape', 'Escape', 27); await h.calm();

  // Leaving with changes asks first.
  await open(names.find((n) => n.startsWith('plant')));
  await h.key('e', 'KeyE', 69); await editorReady();
  await h.key('r', 'KeyR', 82); await h.key('r', 'KeyR', 82); await h.calm();
  await h.key('z', 'KeyZ', 90, 2); await h.calm();
  check('two quick turns undo one at a time', await h.run(`const c=document.querySelector('.hz-editor-pic'); return c.width > c.height`));
  await h.key('Escape', 'Escape', 27); await h.calm();
  check('leaving asks first', await h.run(`return document.querySelector('.hz-editor [role=dialog]')?.textContent.includes('Leave without saving')`));
  await h.shot(work + '/6-leave.png');
  await button('Keep editing'); await h.calm();
  check('keep editing stays', (await has('.hz-editor')) && !(await has('.hz-editor [role=dialog]')));
  await h.key('Escape', 'Escape', 27); await h.calm();
  await button('Leave'); await h.calm();
  check('leave closes it and the viewer is still there', !(await has('.hz-editor')) && (await has('.hz-viewer')));
  check('nothing was saved', (await h.invoke('edit_older', { id: await idOf('plant.png') })).length === 0);
  // Closing the window with changes asks too, and an update doesn't begin.
  const shutWindow = () => execFileSync('powershell', ['-NoProfile', '-Command', `(Get-Process -Id ${h.app.pid}).CloseMainWindow()`]);
  await h.key('e', 'KeyE', 69); await editorReady(); await h.key('r', 'KeyR', 82); await h.calm();
  shutWindow(); await h.until(`document.querySelector('.hz-editor [role=dialog]')`);
  await new Promise((r) => setTimeout(r, 2500));
  check('closing the window asks first', h.app.exitCode === null && (await h.run(`return document.querySelector('.hz-editor [role=dialog]').textContent.includes('Close Hizou')`)));
  check('an update waits too', /Save or leave/.test(await h.invoke('install_update').then(() => '', (e) => e.message)));
  await button('Keep editing'); await h.calm(); check('and it can go on', (await has('.hz-editor')) && h.app.exitCode === null);
  // Windows shuts down: it's told to wait, and the same question comes. With nothing unsaved it isn't held up.
  check('a shutdown waits for an edit', !h.mayShutDown()); await h.until(`document.querySelector('.hz-editor [role=dialog]')`);
  await button('Keep editing'); await h.calm(); check('and the edit is still there', (await has('.hz-editor')) && h.app.exitCode === null);
  await h.key('Escape', 'Escape', 27); await h.calm(); await button('Leave'); await h.calm();
  check('nothing unsaved: it goes on', h.mayShutDown() && h.app.exitCode === null);
  await h.key('e', 'KeyE', 69); await editorReady(); await h.key('r', 'KeyR', 82); await h.calm();
  check('no errors on the page', h.errors.length === 0, h.errors.join(' | '));
  shutWindow(); await h.until(`document.querySelector('.hz-editor [role=dialog]')`);
  const gone = new Promise((r) => h.app.once('exit', r)); await button('Close Hizou').catch(() => {});
  check('Close Hizou closes it', await Promise.race([gone.then(() => true), new Promise((r) => setTimeout(r, 15000, false))]));
} catch (e) { console.log('FAIL', e.message); fails++; await h.shot(work + '/failed.png').catch(() => {}); }
await h.close();
console.log(fails ? `${fails} failed` : 'all ok');
process.exit(fails ? 1 : 0);
