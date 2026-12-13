// Starts Hizou on a test library and drives it through WebView2's DevTools port.
// Used by the scripts beside it; never touches the real library.
import { spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function launch(data, { exe = 'src-tauri/target/release/hizou.exe', port = 9333, args = [], env = {} } = {}) {
  const started = performance.now();
  const app = spawn(resolve(exe), args, { env: { ...process.env, ...env, HIZOU_DATA: resolve(data), HIZOU_E2E_PORT: String(port) }, stdio: 'ignore' });
  let page;
  for (let i = 0; i < 1200 && !page; i++) { // up to a minute: a busy PC can be slow
    await sleep(50);
    page = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json()).then((l) => l.find((t) => t.type === 'page' && t.url.startsWith('http://tauri.localhost/') && !t.url.includes('blank')), () => null);
  }
  if (!page) { app.kill(); throw new Error('Hizou did not start'); }
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((r) => (ws.onopen = r));
  let id = 0;
  const waiting = new Map(), errors = [];
  ws.onmessage = (m) => {
    const v = JSON.parse(m.data);
    if (v.id) { waiting.get(v.id)?.(v); waiting.delete(v.id); }
    if (v.method === 'Runtime.exceptionThrown') errors.push(v.params.exceptionDetails.exception?.description ?? v.params.exceptionDetails.text);
    if (v.method === 'Log.entryAdded' && v.params.entry.level === 'error') errors.push(v.params.entry.text + ' ' + (v.params.entry.url ?? ''));
  };
  const send = (method, params = {}) => new Promise((r) => { waiting.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
  await send('Runtime.enable'); await send('Log.enable');
  const run = async (code) => {
    const r = (await send('Runtime.evaluate', { expression: `(async()=>{${code}})()`, awaitPromise: true, returnByValue: true })).result;
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? String(r.exceptionDetails.exception?.value));
    return r.result.value;
  };
  return {
    app, send, run, errors, started,
    invoke: (cmd, args = {}) => run(`return await window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)})`),
    until: async (code, ms = 20000) => { for (const t = Date.now(); Date.now() - t < ms; await sleep(50)) if (await run(`return !!(${code})`).catch(() => false)) return; throw new Error('Timed out waiting for: ' + code); },
    shot: async (file) => writeFileSync(file, Buffer.from((await send('Page.captureScreenshot', { format: 'png' })).result.data, 'base64')),
    key: async (key, code = key, vk = 0, modifiers = 0) => { for (const type of ['keyDown', 'keyUp']) await send('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode: vk, modifiers }); },
    close: async () => { app.kill(); await sleep(300); },
  };
}
