// The phone's pages (with tests/phone-mock.ts) and the setup's, in every language and with texts 40 % longer, in a browser without a
// window: node tests/langs-web.mjs <work folder> [folder for pictures] [de,es]. Needs no phone and installs nothing.
import { spawn } from 'node:child_process';
import { createReadStream, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer as serve } from 'node:http';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';
import { PLAIN, TIGHT } from './tight.mjs';

const [work, pictures, only] = process.argv.slice(2), own = join(work, 'edge-' + process.pid), root = fileURLToPath(new URL('../', import.meta.url)), LANGS = only ? only.split(',') : ['de', 'es', 'ru', 'zh', 'ja', 'ko', 'long'];
mkdirSync(own, { recursive: true }); if (pictures) mkdirSync(pictures, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms)), soon = async (f, ms = 20000) => { for (const t = Date.now(); ; await sleep(60)) { const v = await f().catch(() => null); if (v || Date.now() - t > ms) return v; } };
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${ok ? '' : extra}`); if (!ok) fails++; };
setTimeout(() => { console.log('too long'); end(1); }, 600000).unref();

const vite = await createServer({ configFile: join(root, 'vite.phone.config.ts'), root: join(root, 'phone'), logLevel: 'error', cacheDir: join(work, 'vite'), server: { port: 0, strictPort: false, hmr: false, fs: { allow: [root] } } });
await vite.listen(); const phone = vite.resolvedUrls.local[0];
const KIND = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2' };
const ui = serve((q, a) => { const f = join(root, 'installer/ui', new URL(q.url, 'http://x').pathname.replace(/^\/$/, '/index.html')); if (!existsSync(f)) { a.statusCode = 404; return a.end(); } a.setHeader('Content-Type', KIND[extname(f)] ?? 'text/plain'); createReadStream(f).pipe(a); }).listen(0, '127.0.0.1');
await new Promise((r) => ui.once('listening', r));

const edge = spawn(['C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', 'C:/Program Files/Microsoft/Edge/Application/msedge.exe'].find((f) => existsSync(f)), ['--headless=new', '--remote-debugging-port=0', `--user-data-dir=${own}`, '--no-first-run', '--disable-sync', '--mute-audio', '--disable-extensions', 'about:blank'], { stdio: 'ignore' });
process.on('exit', () => edge.kill());
const end = async (code) => { setTimeout(() => process.exit(code), 8000); /* a browser that closes doesn't always answer (2026-12-30) */ await send('Browser.close').catch(() => {}); ui.close(); await vite.close(); await Promise.race([new Promise((r) => edge.once('exit', r)), sleep(5000)]); process.exit(code); };
const port = await soon(async () => readFileSync(join(own, 'DevToolsActivePort'), 'utf8').split('\n')[0]);
const target = await soon(async () => (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === 'page'));
const ws = new WebSocket(target.webSocketDebuggerUrl); await new Promise((r) => (ws.onopen = r));
let id = 0; const waiting = new Map(), errors = [];
ws.onmessage = (m) => { const v = JSON.parse(m.data); waiting.get(v.id)?.(v.result); waiting.delete(v.id); if (v.method === 'Runtime.exceptionThrown') errors.push(v.params.exceptionDetails.exception?.description ?? v.params.exceptionDetails.text); };
const send = (method, params = {}) => new Promise((r) => { waiting.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
const run = async (code) => { const r = await send('Runtime.evaluate', { expression: `(async()=>{${code}})()`, awaitPromise: true, returnByValue: true }); if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description); return r.result.value; };
const shot = async (file) => writeFileSync(file, Buffer.from((await send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
await send('Runtime.enable'); await send('Page.enable');
const size = (width, height, mobile) => send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: mobile ? 2 : 1, mobile });
const go = async (url, there) => { await send('Page.navigate', { url: 'about:blank' }); await send('Page.navigate', { url }); if (!(await soon(() => run(`return !!(${there})`)))) throw new Error(`${url} never came`); await sleep(300); await soon(() => run(`return !document.querySelector('.wg:not(#gate)')`), 6000); await sleep(700); };
const table = (l) => JSON.parse(readFileSync(join(root, `src/lang/${l === 'long' ? 'de' : l}.json`), 'utf8'));
const longer = (s) => `${s}${s.length > 12 ? ' ' : ''}${'wxyz '.repeat(s.length).slice(0, Math.max(1, Math.round(s.length * 0.4))).trim()}¦`;
// A screen still sliding in lies over its neighbour, and on a full PC a fixed wait is too short for it (2026-12-30).
const still = () => soon(() => run(`return document.getAnimations().every((a) => a.playState !== 'running' || a.effect?.getComputedTiming().endTime === Infinity)`), 5000);
const look = async (l, name, file) => { await still();
  const tight = await run(TIGHT); check(`${l}: ${name} fits`, !tight.length, tight.join('\n       '));
  if (l === 'long') { const plain = await run(PLAIN); check(`every text of ${name} can be translated`, !plain.length, plain.join('\n       ')); }
  if (pictures || l === 'long') await shot(l === 'long' ? join(work, `long ${file}.png`) : join(pictures, `Hizou ${l} ${file}.png`));
};

// The phone: nothing brought yet, its pages, and its settings from top to bottom.
await size(390, 844, true);
for (const l of LANGS) {
  const w = l === 'long' ? Object.fromEntries(Object.entries(table(l)).map(([k, v]) => [k, Array.isArray(v) ? v.map(() => longer(k)) : longer(k.split('||')[0])])) : table(l), ask = `lang=${l === 'long' ? 'de&long' : l}`;
  await go(`${phone}?new&${ask}`, `document.querySelector('.ph, .ph-setup, main') && document.body.innerText.length > 40`); await look(l, 'the phone, first start', 'phone start');
  await go(`${phone}?own&sealed&mix&pin&${ask}`, `document.querySelector('.ph') && document.body.innerText.length > 40`); await look(l, 'the phone', 'phone hall');
  const tap = (text) => run(`const b = [...document.querySelectorAll('button')].find((b) => ((b.getAttribute('aria-label') ?? b.textContent).trim() === ${JSON.stringify(text)} || b.matches('.hm-door') && b.textContent.includes(${JSON.stringify(text)})) && b.getBoundingClientRect().width); if (!b) throw new Error('no button ' + ${JSON.stringify(text)}); b.click()`);
  for (const [k, file] of [['Folders', 'phone folders'], ['Search', 'phone search'], ['Images', 'phone images'], ['Settings', 'phone settings']]) {
    try { if (k === 'Settings') await go(`${phone}?own&sealed&mix&pin&${ask}`, `document.querySelector('.ph') && document.body.innerText.length > 40`); await tap(w[k]); await sleep(900); await look(l, 'the phone, ' + k, file); } catch (e) { check(`${l}: ${k} on the phone`, false, e.message); }
  }
  // A folder with others in it: which of them show here too. (Its own page: `own` has folders without any.)
  try {
    const seen = () => run(`return document.querySelector('.ph-count').textContent`), open = async () => { await run(`document.querySelector(${JSON.stringify(`[aria-label=${JSON.stringify(w['Sort and filter'])}]`)}).click()`); await sleep(500); };
    await go(`${phone}?${ask}`, `document.querySelector('.ph') && document.body.innerText.length > 40`); await tap(w.Folders); await sleep(700);
    await run(`[...document.querySelectorAll('.ph-cell')].find((b) => b.textContent.includes('Library')).click()`); await sleep(900);
    const all = await seen(); await open(); await look(l, 'the phone, sort and filter in a folder', 'phone folder sheet');
    await run(`document.querySelector('.ph-sheet .ph-wide').click()`); await sleep(900); await look(l, 'the phone, which subfolders', 'phone subfolders');
    const ticks = `[...document.querySelectorAll('.ph-subs input')]`, first = await run(`return ${ticks}.length`);
    await run(`${ticks}[1].click()`); await sleep(300);
    const after = await run(`return JSON.stringify({ off: ${ticks}.filter((t) => !t.checked).length, kept: JSON.parse(localStorage.getItem('hizou.leftOut') ?? '[]').length, small: ${ticks}.some((t) => t.closest('label').getBoundingClientRect().height < 44) })`);
    await look(l, 'the phone, a subfolder left out', 'phone subfolders out'); await run(`document.querySelector('.ph-shade').click()`); await sleep(600);
    const fewer = await seen(); check(`${l}: a subfolder left out is out, and it is kept`, first === 4 && after === '{"off":3,"kept":1,"small":false}' && fewer !== all, `${first} ${after} ${all} ${fewer}`);
    await open(); await look(l, 'the phone, the button says how many', 'phone folder sheet out'); await run(`localStorage.removeItem('hizou.leftOut')`);
  } catch (e) { check(`${l}: subfolders on the phone`, false, e.stack); }
  const tall = await run(`const e = [...document.querySelectorAll('*')].filter((e) => e.scrollHeight > e.clientHeight + 200 && /auto|scroll/.test(getComputedStyle(e).overflowY)).pop(); if (e) { window.long = e; return Math.ceil(e.scrollHeight / e.clientHeight); } return 0`);
  for (let i = 1; i < tall; i++) { await run(`window.long.scrollTop = window.long.clientHeight * ${i}`); await sleep(250); await look(l, `the phone, Settings ${i + 1}`, `phone settings ${i + 1}`); }
}

// The setup: each of its screens.
await size(820, 520, false);
await send('Page.addScriptToEvaluateOnNewDocument', { source: `if (!window.__TAURI_INTERNALS__) { const q = new URLSearchParams(location.search), f = async () => {};
  window.__TAURI__ = { core: { invoke: async (c) => (c === 'info' ? { mode: q.get('mode'), version: '1.9.0', dir: 'C:\\\\Users\\\\Someone\\\\AppData\\\\Local\\\\Programs\\\\Hizou', library: 'C:\\\\Users\\\\Someone\\\\AppData\\\\Roaming\\\\Hizou', has_library: false, installed: q.get('old'), size_mb: 90, world: 'dark', lang: q.get('lang'), words: await (await fetch('/words.json?' + q.get('l'))).json() } : c === 'install' || c === 'uninstall' ? new Promise(() => {}) : null) }, event: { listen: async () => f }, window: { getCurrentWindow: () => ({ show: f, minimize: f }) } }; }` });
let words = {}; ui.prependListener('request', (q, a) => { if (q.url.startsWith('/words.json')) { a.setHeader('Content-Type', 'application/json'); a.end(JSON.stringify(words)); } });
const show = (id) => `document.querySelector('#${id}.on')`;
for (const l of LANGS) {
  words = l === 'long' ? Object.fromEntries(Object.keys(table(l)).map((k) => [k, longer(k.split('||')[0])])) : table(l);
  const at = `http://127.0.0.1:${ui.address().port}/?lang=${l === 'long' ? 'de' : l}&mode=`;
  await go(at + 'install', show('s-welcome')); await look(l, 'the setup', 'setup');
  await go(at + 'install&old=1.8.1', show('s-welcome')); await look(l, 'the setup over an older one', 'setup update');
  await go(at + 'install&old=2.0.0', show('s-welcome')); await look(l, 'the setup over a newer one', 'setup older');
  await run(`document.querySelector('#btnInstall').click()`); await soon(() => run(`return !!${show('s-progress')}`)); await sleep(500); await look(l, 'the setup at work', 'setup work');
  for (const s of ['s-done', 's-removed', 's-error']) { await run(`document.querySelector('.screen.on').classList.remove('on'); document.querySelector('#${s}').classList.add('on')`); await sleep(400); await look(l, `the setup, ${s}`, `setup ${s.slice(2)}`); }
  await go(at + 'uninstall', show('s-confirm')); await look(l, 'the uninstaller', 'uninstall');
}
check('no error on any page', !errors.length, [...new Set(errors)].join('\n'));
console.log(fails ? `${fails} FAILED` : 'all good');
await end(fails ? 1 : 0);
