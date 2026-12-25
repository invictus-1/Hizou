// Starts Hizou on a test library and drives it through WebView2's DevTools port.
// Used by the scripts beside it; never touches the real library.
// Nothing here waits a fixed time for something to happen: a slow PC gets the time it needs, and a quick one goes on at once.
import { execFileSync, spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { existsSync, writeFileSync } from 'node:fs';
import { connect, createServer } from 'node:net';
import { delimiter, join, resolve } from 'node:path';

/**
 * A video or a picture that can be read in this file, by what always stands around its marks. Four letters alone come
 * up by chance in what's encrypted: about once in fifty runs with 80 MB of it (seen 2026-12-17).
 */
export const readable = (b) => ['ftypisom', 'ftypiso5', 'ftypiso6', 'ftypmp42', 'WEBVTT', '\x00\x10JFIF\x00'].some((x) => b.includes(x, 0, 'latin1')) || [['moof', 'mfhd', 8], ['Lavc', '.', 6]].some(([x, next, at]) => { for (let i = b.indexOf(x, 0, 'latin1'); i >= 0; i = b.indexOf(x, i + 1, 'latin1')) if (b.toString('latin1', i + at, i + at + next.length) === next) return true; return false; });

/** Every line says when it came, so a slow step can be found. */
const began = Date.now(), print = console.log;
console.log = (...a) => print(...a, `  +${((Date.now() - began) / 1000).toFixed(1)}`);

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** A port of this script's own, so several can run beside each other. Every start in one script has the same. */
export const PORT = await new Promise((ok) => { const s = createServer().listen(0, '127.0.0.1', () => { const { port } = s.address(); s.close(() => ok(port)); }); });

/** Asks again until it's so, and returns what came last. For what has to become true, never for what must stay as it is. */
export async function soon(ask, ms = 20000) {
  for (const t = Date.now(); ; await sleep(50)) {
    const v = await Promise.resolve().then(ask).catch((e) => { if (Date.now() - t >= ms) throw e; });
    if (v || Date.now() - t >= ms) return v;
  }
}

/** The page rests: nothing in it has changed for a moment, and nothing is moving. */
const RESTS = `return new Promise((ok) => {
  let last = performance.now(); const end = last + 1500, o = new MutationObserver(() => (last = performance.now()));
  o.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  const t = setInterval(() => {
    const now = performance.now(), moving = document.getAnimations().some((a) => a.playState === 'running' && Number.isFinite(a.effect?.getComputedTiming().endTime));
    const quiet = now - last > 120 && !moving;
    if (quiet || now > end) { clearInterval(t); o.disconnect(); ok(quiet); }
  }, 30);
})`;
/** Work that goes on for long behind the page. */
const LONG = /\/(scan|make_media|plugin%3Aevent)/;

/**
 * With HIZOU_TEST_NO_FFMPEG=1 Hizou finds no ffmpeg, like on most people's PCs, and makes covers and little pictures with the
 * player instead. Much less work for tests that aren't about previews. The others run as on a PC that has it.
 */
const NO_FFMPEG = process.env.HIZOU_TEST_NO_FFMPEG ? { PATH: process.env.PATH.split(delimiter).filter((d) => d && !existsSync(join(d, 'ffmpeg.exe')) && !existsSync(join(d, 'ffprobe.exe'))).join(delimiter) } : {};

export async function launch(data, { exe = 'src-tauri/target/release/hizou.exe', port = PORT, args = [], env = {} } = {}) {
  const started = performance.now();
  const app = spawn(resolve(exe), args, { env: { ...process.env, HIZOU_LANG: 'en', ...NO_FFMPEG, ...env, HIZOU_DATA: resolve(data), HIZOU_E2E_PORT: String(port) }, stdio: 'ignore' });
  // Writes down where it crashes (Security/fast/crash.py): node switches Windows' own records off for what it starts.
  if (process.env.CRASH_PY) spawn('python', [process.env.CRASH_PY, String(app.pid), process.env.CRASH_OUT, process.env.CRASH_PDB ?? ''], { stdio: 'ignore' }).on('error', () => {});
  let page;
  for (let i = 0; i < 1200 && !page; i++) { // up to a minute: a busy PC can be slow
    await sleep(50);
    page = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json()).then((l) => l.find((t) => t.type === 'page' && t.url.startsWith('http://tauri.localhost/') && !t.url.includes('blank')), () => null);
  }
  if (!page) { app.kill(); throw new Error('Hizou did not start'); }
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((r) => (ws.onopen = r));
  let id = 0;
  const waiting = new Map(), errors = [], asked = new Map();
  ws.onmessage = (m) => {
    const v = JSON.parse(m.data);
    if (v.id) { waiting.get(v.id)?.(v); waiting.delete(v.id); }
    if (v.method === 'Inspector.targetCrashed') { errors.push('The page crashed'); over('The page crashed'); }
    if (v.method === 'Runtime.exceptionThrown') errors.push(v.params.exceptionDetails.exception?.description ?? v.params.exceptionDetails.text);
    if (v.method === 'Network.requestWillBeSent' && v.params.request.url.startsWith('http://ipc.localhost/') && !LONG.test(v.params.request.url)) asked.set(v.params.requestId, Date.now());
    if (v.method === 'Network.loadingFinished' || v.method === 'Network.loadingFailed') asked.delete(v.params.requestId);
    if (v.method === 'Log.entryAdded' && v.params.entry.level === 'error') errors.push(v.params.entry.text + ' ' + (v.params.entry.url ?? ''));
  };
  /** Nobody will answer any more. */
  const over = (why) => { for (const r of waiting.values()) r({ result: { exceptionDetails: { text: why, exception: { value: why } } } }); waiting.clear(); };
  /** How it ended: 0 is a normal end, a big number a crash, nothing at all means only its page is gone. */
  const gone = () => `Hizou is closed (${app.exitCode === null && app.signalCode === null ? 'the program itself still runs' : `it ended with ${app.signalCode ?? app.exitCode}`})`;
  ws.onclose = () => setTimeout(() => over(gone()), 300);
  const send = (method, params = {}) => new Promise((r, no) => { if (ws.readyState > 1) return setTimeout(() => no(new Error(gone())), 300); waiting.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
  await send('Inspector.enable'); await send('Runtime.enable'); await send('Log.enable'); await send('Network.enable');
  const run = async (code) => {
    let late;
    const r = (await Promise.race([send('Runtime.evaluate', { expression: `(async()=>{${code}})()`, awaitPromise: true, returnByValue: true }),
      new Promise((ok) => { late = setTimeout(ok, 150000, { result: { exceptionDetails: { exception: { value: 'The page gave no answer for 150 s to: ' + code.slice(0, 120) } } } }); })])).result;
    clearTimeout(late);
    if (!r) throw new Error('The page went away meanwhile');
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? String(r.exceptionDetails.exception?.value));
    return r.result.value;
  };
  // The page is there a moment before its way to ask Hizou is.
  await soon(() => run('return !!window.__TAURI_INTERNALS__').catch(() => false), 60000);
  /** Until the page rests and has every answer it asked Hizou for. At most `ms`. */
  const calm = async (ms = 4000) => { for (const t = Date.now(); Date.now() - t < ms && ws.readyState === 1; await sleep(30)) if (!asked.size && (await run(RESTS).catch(() => false)) && !asked.size) return; };
  /** The page goes away after `code`, and the new one is there. */
  const anew = async (code) => {
    await run(`window.before = true; ${code}`);
    await soon(() => run(`return !window.before && document.readyState === 'complete' && !!window.__TAURI_INTERNALS__ && !!document.querySelector('#root > *')`).catch(() => false), 30000);
    asked.clear(); await calm();
  };
  /** The player's own way in (player.rs): asks mpv something, or presses its keys. (Windows says a posted mouse isn't over the window.) */
  let line, rest = '';
  const replies = new Map();
  const mpv = async (...command) => {
    line ??= await soon(() => new Promise((ok, no) => { const c = connect(`\\\\.\\pipe\\hizou-test-${port}`, () => ok(c)).on('error', no).on('data', (d) => {
      const all = (rest + d).split('\n'); rest = all.pop();
      for (const x of all) { const v = JSON.parse(x); if (v.request_id) { replies.get(v.request_id)?.(v); replies.delete(v.request_id); } }
    }); }));
    const request_id = ++id;
    return new Promise((ok) => { replies.set(request_id, (v) => ok(v.error === 'success' ? v.data ?? null : null)); line.write(JSON.stringify({ command, request_id }) + '\n'); });
  };
  /** Until this video is on and has begun: before that, its keys do nothing. Returns where it is, in seconds. */
  const plays = (name) => soon(async () => (String(await mpv('get_property', 'path')).includes(name) && (await mpv('get_property', 'time-pos'))) || 0, 30000);
  /** One PowerShell (player-input.ps1) for the player's window and for pictures of the whole one, for as long as Hizou runs. */
  let hands, answers, turn = Promise.resolve();
  const input = (what) => (turn = turn.catch(() => {}).then(async () => {
    if (!hands) {
      hands = spawn('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', resolve(import.meta.dirname, 'player-input.ps1'), '-ProcessId', String(app.pid)], { stdio: ['pipe', 'pipe', 'inherit'] });
      answers = createInterface({ input: hands.stdout })[Symbol.asyncIterator]();
    }
    hands.stdin.write(what + '\n');
    const { value, done } = await answers.next();
    if (done) throw new Error('the helper for the player is gone');
    const said = value.slice(0, -1);
    if (said.startsWith('!')) throw new Error(said.slice(1));
    return said.split('|');
  }));
  return {
    app, send, input, run, errors, started, port, calm, mpv, plays,
    /** Asks Hizou. While it's busy with something else, it's asked again, as a person would. */
    invoke: async (cmd, args = {}) => {
      for (const t = Date.now(); ; await sleep(150)) try { return await run(`return await window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)})`); } catch (e) { if (!/still busy/.test(e.message) || Date.now() - t > 90000) throw e; }
    },
    /** Loads the page again, with `code` before that. */
    reload: (code = '') => anew(`${code}; setTimeout(() => location.reload(), 0)`),
    /** Loads it again so new library folders show. */
    remap: (code = '') => anew(`${code}; setTimeout(() => window.__TAURI_INTERNALS__.invoke('remap'), 0)`),
    until: async (code, ms = 30000) => { for (const t = Date.now(); Date.now() - t < ms; await sleep(50)) if (await run(`return !!(${code})`).catch(() => false)) return; throw new Error('Timed out waiting for: ' + code); },
    /** What Windows asks before it shuts down. False: Hizou has it wait. With `anyway` it only says that it does now. */
    mayShutDown: (anyway = false) => {
      const said = execFileSync('powershell', ['-NoProfile', '-Command', `Add-Type 'using System; using System.Runtime.InteropServices; public static class Q { [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeoutW(IntPtr h, uint m, IntPtr w, IntPtr l, uint how, uint ms, out IntPtr said); }'; $said = [IntPtr]7; $done = [Q]::SendMessageTimeoutW((Get-Process -Id ${app.pid}).MainWindowHandle, ${anyway ? '0x16, [IntPtr]1' : '0x11, [IntPtr]0'}, [IntPtr]0, 0, 20000, [ref]$said); "$done $said"`], { encoding: 'utf8' }).trim();
      if (!/^1 [01]$/.test(said)) throw new Error('no answer to the shutdown: ' + said);
      return said === '1 1';
    },
    /** The whole window as Windows has it, video included. */
    photo: (file) => input('shot ' + resolve(file)),
    shot: async (file) => writeFileSync(file, Buffer.from((await send('Page.captureScreenshot', { format: 'png' })).result.data, 'base64')),
    key: async (key, code = key, vk = 0, modifiers = 0) => { for (const type of ['keyDown', 'keyUp']) await send('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode: vk, modifiers }); },
    /** Ends it, and waits until its browser part is gone too: that holds its files for a moment. */
    close: async () => {
      const gone = app.exitCode !== null || app.signalCode !== null ? null : new Promise((r) => app.once('exit', r));
      app.kill(); await gone; ws.close(); line?.destroy(); hands?.stdin.end();
      await soon(() => fetch(`http://127.0.0.1:${port}/json`, { signal: AbortSignal.timeout(500) }).then(() => false, (e) => e.name !== 'TimeoutError'), 10000);
    },
  };
}
