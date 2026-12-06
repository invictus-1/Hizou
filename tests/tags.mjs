// Folders, tagging and tags on a demo library, with the real tagger download (1 GB):
// node tests/tags.mjs <demo library folder> <folder with a few pictures> <empty work folder>
import { existsSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { launch, sleep } from './drive.mjs';

const [lib, extra, work] = process.argv.slice(2).map((p) => resolve(p));
const data = work + '/data';
if (existsSync(data)) throw new Error('Use an empty work folder');
mkdirSync(data, { recursive: true });
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };

const h = await launch(data);
const click = (text) => h.run(`const b=[...document.querySelectorAll('.hz-side button')].find(b=>b.querySelector('span')?.textContent===${JSON.stringify(text)}); b.click()`);
const type = (sel, text) => h.run(`const e=document.querySelector(${JSON.stringify(sel)}); e.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(e,${JSON.stringify(text)}); e.dispatchEvent(new Event('input',{bubbles:true}))`);
const button = (text, within = 'body') => h.run(`const b=[...document.querySelectorAll(${JSON.stringify(within + ' button')})].find(b=>b.textContent.trim()===${JSON.stringify(text)}); if(!b) throw new Error('no button '+${JSON.stringify(text)}); b.click()`);
const count = async () => parseInt((await h.run(`return document.querySelector('.hz-n')?.textContent ?? ''`)).replace(/,/g, ''));
const remap = async () => { await h.run(`setTimeout(() => window.__TAURI_INTERNALS__.invoke('remap'), 50)`); await sleep(1500); };
const status = () => h.invoke('tagger_status');
const until = async (what, f, ms) => { for (const t = Date.now(); Date.now() - t < ms; await sleep(200)) if (await f()) return; throw new Error('Timed out: ' + what); };
try {
  await h.until(`document.querySelector('.hz-welcome')`);
  await h.invoke('add_root', { path: lib });
  await remap();
  await h.until(`document.querySelectorAll('.hz-card').length >= 5`);
  check('+ beside Folders', await h.run(`return !!document.querySelector('.hz-side [aria-label="Add folders"], .hz-side [title*="Add"]')`));
  await h.invoke('add_root', { path: extra });
  await remap();
  await h.until(`!document.querySelector('.hz-job') && document.querySelectorAll('.hz-card').length >= 5`, 90000);
  const before = (await h.invoke('library')).rows.length;

  // The tagger: download, pause, carry on
  await click('Tags'); await sleep(400);
  await h.shot(work + '/1-before.png');
  await button('Tag my library');
  await until('download starts', async () => (await status()).now.phase === 'downloading' && (await status()).now.done > 2e7, 60000);
  await h.shot(work + '/2-download.png');
  await button('Pause');
  await until('pause', async () => !(await status()).now.phase, 10000);
  const half = await status();
  check('paused', !half.on && !half.ready);
  await sleep(300);
  await button('Tag my library');
  await until('carry on', async () => (await status()).now.phase === 'downloading', 20000);
  check('carries on where it stopped', (await status()).now.done > 2e7, (await status()).now.done);
  await until('download', async () => (await status()).ready, 500000);
  console.log('     downloaded');
  await until('tagging', async () => { const s = await status(); if (s.now.error) throw new Error(s.now.error); return !s.left && !s.now.phase; }, 300000);
  await sleep(1500);
  await h.shot(work + '/3-tags.png');
  const all = await h.run(`return [...document.querySelectorAll('.hz-tagitem')].map((b) => b.querySelector('span').textContent + ' ' + b.querySelector('em').textContent)`);
  check('tags found', all.length > 10, `${all.length}: ${all.slice(0, 25).join(', ')}`);

  // Searching: a tag, then everything but that tag
  const top = all[0].replace(/ \d+$/, ''), n = Number(all[0].match(/\d+$/)[0]);
  await h.run(`document.querySelector('.hz-tagitem > button').click()`); await sleep(400);
  check('a tag opens its files', (await count()) === n, `${top}: ${await count()} of ${n}`);
  await click('Images'); await sleep(300);
  const images = await count();
  await type('.hz-search input', top); await sleep(300);
  await h.shot(work + '/4-search.png');
  await h.run(`document.querySelector('.hz-suggest button').click()`); await sleep(300);
  const withTag = await count();
  await h.run(`document.querySelector('.hz-chip').click()`); await sleep(200);
  await type('.hz-search input', '-' + top); await sleep(300);
  await h.run(`document.querySelector('.hz-suggest button').click()`); await sleep(300);
  check('with and without a tag add up', withTag + (await count()) === images, `${withTag} + ${await count()} = ${images}`);
  await h.run(`document.querySelector('.hz-chip').click()`); await sleep(300);

  // Tagging several by hand
  await h.run(`document.querySelector('.hz-scroll').focus?.()`);
  await h.key('a', 'KeyA', 65, 2); await sleep(400);
  await h.shot(work + '/5-select.png');
  check('Ctrl+A selects all', await h.run(`return document.body.innerText.includes('${images} selected') || document.body.innerText.includes('${images} files selected')`));
  const items = (await h.invoke('library')).rows.filter((r) => r[2] === 1).map((r) => r[1]);
  await h.key('Escape', 'Escape', 27); await sleep(200);
  const mine = await h.invoke('tag_items', { items: items.slice(0, 3), name: 'my own tag', on: true });
  await remap(); await h.until(`document.querySelectorAll('.hz-card').length >= 5`); await sleep(800);
  await click('Tags'); await sleep(500);
  const shown = (name) => h.run(`return [...document.querySelectorAll('.hz-tagitem')].find((b) => b.querySelector('span').textContent === ${JSON.stringify(name)})?.querySelector('em').textContent ?? null`);
  check('a tag added by hand', (await shown('my own tag')) === '3');

  // Rename, remove, bring back
  await h.invoke('rename_tag', { id: mine, name: 'better name' });
  const id = await h.run(`const raw = await window.__TAURI_INTERNALS__.invoke('tags'); const len = new DataView(raw).getUint32(0, true); return JSON.parse(new TextDecoder().decode(new Uint8Array(raw, 4, len))).find((t) => t[1] === ${JSON.stringify(top)})[0]`);
  await h.invoke('block_tag', { id, on: true });
  await remap(); await sleep(800); await click('Tags'); await sleep(500);
  check('renamed', (await shown('better name')) === '3' && (await shown('my own tag')) === null);
  check('removed from everything', (await shown(top)) === null);
  await h.shot(work + '/6-removed.png');
  await h.invoke('block_tag', { id, on: false });
  await remap(); await sleep(800); await click('Tags'); await sleep(500);
  check('brought back', (await shown(top)) === String(n), await shown(top));

  // Details, with the moments in a video
  await click('Videos'); await sleep(400);
  await h.run(`document.querySelector('.hz-more').click()`); await sleep(700);
  await h.shot(work + '/7-details.png');

  // Taking a folder out keeps its files on disk and its history in the library
  const root = (await h.invoke('library')).roots.find((r) => r.path.toLowerCase() === extra.toLowerCase());
  await h.invoke('remove_root', { id: root.id });
  check('folder removed', (await h.invoke('library')).rows.length < before && existsSync(extra));
  await h.invoke('add_root', { path: extra });
  check('folder added again, tags and all', (await h.invoke('library')).rows.length === before && (await status()).left === 0);
  await click('Settings'); await sleep(400);
  await h.shot(work + '/8-settings.png');
  check('no errors', !h.errors.length, h.errors.slice(0, 3).join(' | '));
} catch (e) { fails++; console.log('FAIL', e.message); await h.shot(work + '/failed.png').catch(() => {}); }
await h.close();
console.log(fails ? `${fails} failed` : 'All good');
process.exit(fails ? 1 : 0);
