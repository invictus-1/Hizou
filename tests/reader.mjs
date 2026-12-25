// What a screen reader and the keyboard get, on made-up pictures only: node tests/reader.mjs <empty work folder> [exe]
// The keyboard is really on the card you're on, a question keeps it and gives it back, the harmless button has it when
// something is deleted, and the page, the folder and the ticks say what's chosen. Needs no ffmpeg.
import { cpSync, mkdirSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { launch, sleep, soon } from './drive.mjs';

const work = resolve(process.argv[2]), data = join(work, 'data'), pics = join(work, 'pics'), exe = process.argv[3];
for (const d of [data, pics]) mkdirSync(d, { recursive: true });
const icon = resolve(import.meta.dirname, '../src-tauri/icons/icon.png');
for (let i = 1; i <= 300; i++) cpSync(icon, join(pics, `Leaf ${String(i).padStart(3, '0')}.png`));

let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const h = await launch(data, exe ? { exe } : {});
/** The element the keyboard is on, as a reader is told of it. */
const at = () => h.run(`const a=document.activeElement, r=a.getBoundingClientRect(); return { i: a.dataset.i ? Number(a.dataset.i) : -1, role: a.getAttribute('role'), name: a.getAttribute('aria-label') ?? a.textContent.trim(), chosen: a.getAttribute('aria-selected'), pos: a.getAttribute('aria-posinset'), of: a.getAttribute('aria-setsize'), stop: a.tabIndex, frame: a.classList.contains('hz-focus'), seen: r.top >= 0 && r.bottom <= innerHeight + 1, body: a === document.body, tag: a.className }`);
const press = async (key, vk, mods = 0, code = key) => {
  // Enter presses a button with its letter, not with the key alone.
  if (key === 'Enter') { await h.send('Input.dispatchKeyEvent', { type: 'keyDown', key, code, windowsVirtualKeyCode: vk, text: '\r' }); await h.send('Input.dispatchKeyEvent', { type: 'keyUp', key, code, windowsVirtualKeyCode: vk }); } else await h.key(key, code, vk, mods);
  await h.calm();
};
const tab = (back) => press('Tab', 9, back ? 8 : 0);
const has = (sel) => h.run(`return !!document.querySelector(${JSON.stringify(sel)})`);
const page = async (view, more = '') => { await h.reload(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.sort','{"by":"name","desc":false,"seed":1}'); localStorage.setItem('hizou.view',${JSON.stringify(JSON.stringify(view))}); ${more}`); await h.until(`document.querySelector('.hz-card,.hz-line[data-i]')`); await h.calm(); };
const button = (t) => h.run(`[...document.querySelectorAll('.hz-dialog button,.hz-menu button,.hz-side button')].find((b) => b.textContent.trim().startsWith(${JSON.stringify(t)})).click()`).then(() => h.calm());
/** Goes round with Tab and says whether it ever stood outside. */
const stays = async (sel, n = 12) => { const out = []; for (let i = 0; i < n; i++) { await tab(); const o = await h.run(`const a=document.activeElement; return a===document.body||a.closest(${JSON.stringify(sel)}) ? '' : a.className||a.tagName`); if (o) out.push(o); } return out; };

await h.until(`document.querySelector('.hz-welcome,.hz-side')`);
await h.invoke('add_root', { path: pics });
await soon(async () => (await h.invoke('library')).rows.length === 300);
await h.remap(); // the page may show the new folder's files
h.errors.length = 0;
await page({ t: 'images' });

for (const mode of ['grid', 'flow', 'list']) {
  await page({ t: 'images' }, `localStorage.setItem('hizou.mode', ${JSON.stringify(JSON.stringify(mode))})`);
  const sel = mode === 'list' ? '.hz-line[data-i]' : '.hz-card';
  check(`${mode}: one card is a stop for Tab`, (await h.run(`return [...document.querySelectorAll('${sel}')].filter((c) => c.tabIndex === 0).length`)) === 1);
  for (let i = 0; i < 60 && (await at()).i < 0; i++) await tab();
  let a = await at();
  check(`${mode}: Tab reaches the first card, and it's the one you're on`, a.i === 0 && a.frame && a.role === 'option', JSON.stringify(a));
  check(`${mode}: it says which of how many`, a.pos === '1' && a.of === '300' && a.chosen === 'false' && /Leaf 001/.test(a.name), a.name);
  await press(mode === 'list' ? 'ArrowDown' : 'ArrowRight', mode === 'list' ? 40 : 39);
  a = await at(); check(`${mode}: an arrow key takes the keyboard along`, a.i === 1 && a.frame, a.i);
  await press('End', 35); await soon(async () => (await at()).i === 299, 5000);
  a = await at(); check(`${mode}: also to a card that wasn't in the page`, a.i === 299 && a.frame && a.seen, JSON.stringify([a.i, a.seen]));
  await press('Home', 36); await soon(async () => (await at()).i === 0, 5000);
  a = await at(); check(`${mode}: and back`, a.i === 0 && a.seen, a.i);
  for (let i = 0; i < 25; i++) await h.key('PageDown', 'PageDown', 34);
  await soon(async () => (await at()).frame, 5000);
  a = await at(); check(`${mode}: quickly through many pages it ends on the one you're on`, a.frame && a.seen && a.i > 20, a.i);
  await press('Home', 36); await soon(async () => (await at()).i === 0, 5000);
  await press(' ', 32, 0, 'Space');
  a = await at(); check(`${mode}: Space selects it, and that's told`, a.i === 0 && a.chosen === 'true' && (await h.run(`return document.querySelector('.hz-picked b')?.textContent`)) === '1 selected');
  if (mode !== 'list') {
    const t = await h.run(`return [...document.querySelectorAll('.hz-tick')].slice(0, 2).map((t) => [t.getAttribute('role'), t.getAttribute('aria-checked'), t.getAttribute('aria-label')].join('|'))`);
    check(`${mode}: a tick says which and whether`, t[0] === 'checkbox|true|Select Leaf 001' && t[1] === 'checkbox|false|Select Leaf 002', t.join(' '));
  }
  await press(' ', 32, 0, 'Space'); check(`${mode}: Space again takes it back`, (await at()).chosen === 'false' && !(await has('.hz-picked')));
}

await page({ t: 'images' }, `localStorage.setItem('hizou.mode', '"grid"')`);
await press('Home', 36); await press('ArrowRight', 39);
// A mouse button that goes down moves nothing yet, and scrolls nothing.
await soon(() => h.run(`const e=document.querySelector('.hz-scroll'), s=e.getBoundingClientRect(); if ([...document.querySelectorAll('.hz-card')].some((c)=>{const r=c.getBoundingClientRect();return r.top<s.bottom-20&&r.bottom>s.bottom+20})) return true; e.scrollTop+=30; await new Promise(requestAnimationFrame); return false`), 5000);
const before = await h.run(`return [document.querySelector('.hz-focus').dataset.i, document.querySelector('.hz-scroll').scrollTop].join()`);
const low = await h.run(`const s=document.querySelector('.hz-scroll').getBoundingClientRect(), c=[...document.querySelectorAll('.hz-card')].find((c)=>{const r=c.getBoundingClientRect();return r.top<s.bottom-20&&r.bottom>s.bottom+20}); if(!c) return null; const r=c.getBoundingClientRect(); return {x:r.x+r.width/2,y:r.top+10}`);
if (low) {
  await h.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: low.x, y: low.y, button: 'left', clickCount: 1 }); await h.calm();
  check('a mouse button that goes down moves nothing yet', (await h.run(`return [document.querySelector('.hz-focus').dataset.i, document.querySelector('.hz-scroll').scrollTop].join()`)) === before, before);
  // Let go only in the next page: moved while it's down it would be a real drag out of Hizou.
  await page({ t: 'images' }); await h.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: 2, y: 2, button: 'left', clickCount: 1 }); await press('Home', 36); await press('ArrowRight', 39);
} else check('a card at the lower edge to press on', false);

await press('Enter', 13); await h.until(`document.querySelector('.hz-viewer')`);
check('the viewer has the keyboard', await h.run(`return !!document.activeElement.closest('.hz-viewer')`));
let out = await stays('.hz-viewer'); check("Tab stays in the viewer", !out.length, out.join());
await h.run(`document.querySelector('.hz-viewer').focus()`); await press('ArrowRight', 39); await press('Escape', 27); await h.until(`!document.querySelector('.hz-viewer')`); await h.calm();
let a = await at(); check('closed, the keyboard is on the picture you went on to', a.i === 2 && a.frame, JSON.stringify([a.i, a.tag]));

await h.run(`const c=document.activeElement, r=c.getBoundingClientRect(); c.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:r.x+20,clientY:r.y+20}))`); await h.until(`document.querySelector('.hz-menu')`);
await press('Escape', 27); a = await at(); check('a menu gives the keyboard back', a.i === 2, JSON.stringify([a.i, a.tag]));
await h.run(`const c=document.activeElement, r=c.getBoundingClientRect(); c.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:r.x+20,clientY:r.y+20}))`); await h.until(`document.querySelector('.hz-menu')`);
await button('Delete'); await h.until(`document.querySelector('.hz-dialog')`);
a = await at(); check('asked about deleting, the harmless button has the keyboard', a.name === 'Keep', a.name);
out = await stays('.hz-dialog'); check("Tab stays in the question", !out.length, out.join());
check("what's behind is switched off, the messages aren't", await h.run(`return !!document.querySelector('.hz-side').closest('[inert]') && !document.querySelector('.hz-dialog').closest('[inert]')`));
await h.run(`[...document.querySelectorAll('.hz-dialog button')].find((b) => b.textContent === 'Keep').focus()`); await press('Enter', 13);
check('Enter keeps the file', !(await has('.hz-dialog')) && readdirSync(pics).length === 300);
a = await at(); check('and the keyboard is back on its card', a.i === 2, JSON.stringify([a.i, a.tag]));
check('nothing stays switched off', !(await has('[inert]')));

// A question without a field or a chosen button takes the keyboard too, and Esc closes it.
await press(' ', 32, 0, 'Space'); await h.run(`document.querySelector('.hz-picked button[aria-label^="Move"]').click()`); await h.until(`document.querySelector('.hz-dialog')`);
check('another question has the keyboard', await h.run(`return !!document.activeElement.closest('.hz-dialog')`));
await press('Escape', 27); check('Esc closes it', !(await has('.hz-dialog')) && !(await has('[inert]')));

const now = () => h.run(`return [...document.querySelectorAll('.hz-side [aria-current=page]')].map((b) => b.querySelector('span')?.textContent).join()`);
check('the page you are on is told', (await now()) === 'Images', await now());
await button('Settings'); check('another page', (await now()) === 'Settings', await now());
await button('pics'); check('a folder', (await now()) === 'pics', await now());
check('no errors', h.errors.length === 0, h.errors.join('\n').slice(0, 300));
await h.close();
console.log(fails ? `${fails} failed` : 'all good'); process.exit(fails ? 1 : 0);
