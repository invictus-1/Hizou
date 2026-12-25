// Hizou 1.6.1 window fixes, with test copies only (HIZOU_DATA = a test folder).
//   node tests/reopen.mjs <exe> <work> [rounds]   (exe: npx tauri build --debug --no-bundle; work: a test folder)
// A: the page never asks for the window (HIZOU_TEST_NO_SHOW): it must still come up after ~10 s.
// B: close, then start again at once (HIZOU_TEST_SINGLE: one copy, test name): a window must come up every time.
// D: two starts in the same moment, with nothing running: one window, one copy, every time (src-tauri/src/turn.rs).
import { spawn, execFileSync } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { join, resolve } from 'node:path';

const exe = resolve(process.argv[2]);
const root = resolve(process.argv[3]);
const rounds = Number(process.argv[4] || 20);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const ps = (cmd) => execFileSync('powershell', ['-NoProfile', '-Command', cmd]).toString().trim();
const esc = exe.replace(/'/g, "''");
// Every copy of the test exe: pid, Hizou's own window (class "Tauri Window"), visible?, minimized?, command line.
const enumCs = `Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class E {
  delegate bool CB(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(CB f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  public static string Of(uint pid) { string r = "0|False|False"; EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); var c = new StringBuilder(64); GetClassName(h, c, 64); if (p == pid && c.ToString() == "Tauri Window") { r = h + "|" + IsWindowVisible(h) + "|" + IsIconic(h); return false; } return true; }, IntPtr.Zero); return r; }
}
"@`;
const copies = () => {
  const out = ps(`${enumCs}
Get-CimInstance Win32_Process -Filter "Name='hizou.exe'" | Where-Object { $_.ExecutablePath -eq '${esc}' -and $_.CommandLine -notmatch '--tagger' } | ForEach-Object {
  "$($_.ProcessId)|$([E]::Of($_.ProcessId))|$($_.CommandLine)" }`);
  return out ? out.split(/\r?\n/).map((l) => { const [pid, hwnd, vis, icon, ...cmd] = l.split('|'); return { pid: Number(pid), hwnd, visible: vis === 'True', minimized: icon === 'True', cmd: cmd.join('|') }; }) : [];
};
const post = (hwnd, msg, w) => ps(`${enumCs}
[void][E]::PostMessage([IntPtr]${hwnd}, ${msg}, [IntPtr]${w}, [IntPtr]0)`);
const start = (data, extra) => spawn(exe, [], { env: { ...process.env, HIZOU_LANG: 'en', HIZOU_DATA: data, ...extra }, stdio: 'ignore', detached: false });
const closeWin = (pid) => { const c = copies().find((x) => x.pid === pid); if (c && c.hwnd !== '0') post(c.hwnd, 0x10, 0); };
async function until(f, ms) {
  const end = Date.now() + ms;
  for (;;) { const v = f(); if (v) return v; if (Date.now() > end) return null; await sleep(300); }
}
async function stopAll() {
  for (const c of copies()) closeWin(c.pid);
  if (await until(() => copies().length === 0, 15000)) return;
  for (const c of copies()) ps(`Stop-Process -Id ${c.pid} -Force`); // only copies of the test exe
}
let fails = 0;
const say = (ok, what) => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`); if (!ok) fails++; };

if (copies().length) { console.log('A copy of the test exe is already running; stop it first.'); process.exit(2); }

// A
{
  const data = join(root, 'noshow'); mkdirSync(data, { recursive: true });
  const t0 = Date.now();
  const p = start(data, { HIZOU_TEST_NO_SHOW: '1' });
  await sleep(5000);
  const early = copies().find((c) => c.pid === p.pid);
  say(early && !early.visible, `page that never shows it: hidden at 5 s (${early ? (early.visible ? 'visible' : 'hidden') : 'not running'})`);
  const late = await until(() => copies().find((c) => c.pid === p.pid && c.visible), 12000);
  say(!!late, `... and shown by Hizou itself at ${((Date.now() - t0) / 1000).toFixed(1)} s`);
  await stopAll();
}

// C: minimize (as the minimize button does), then start again: the same window comes back, not minimized.
{
  const data = join(root, 'minimize'); mkdirSync(data, { recursive: true });
  const env = { HIZOU_TEST_SINGLE: '1' };
  start(data, env);
  const first = await until(() => copies().find((c) => c.visible), 25000);
  say(!!first, 'minimize test: window shown');
  for (let i = 0; first && i < rounds; i++) {
    await sleep(800);
    post(first.hwnd, 0x112, 0xF020); // the minimize button's own message
    const down = await until(() => copies().find((c) => c.pid === first.pid && c.minimized), 5000);
    start(data, env);
    const up = await until(() => { const c = copies(); return c.length === 1 && c[0].pid === first.pid && c[0].visible && !c[0].minimized ? c[0] : null; }, 10000);
    say(!!down && !!up, `minimize round ${i + 1}: ${down ? 'minimized' : 'NOT minimized'}, started again -> ${up ? 'back on screen' : 'NOT BACK (' + JSON.stringify(copies()) + ')'}`);
    if (!up) break;
  }
  await stopAll();
}

// B
{
  const data = join(root, 'reopen'); mkdirSync(data, { recursive: true });
  const env = { HIZOU_TEST_SINGLE: '1' };
  start(data, env);
  const delays = [0, 50, 100, 150, 200, 300, 400, 500, 700, 900];
  let caught = 0;
  for (let i = 0; i < rounds; i++) {
    const shown = await until(() => { const v = copies().filter((c) => c.visible); return v.length === 1 ? v[0] : null; }, 25000);
    if (!shown) { say(false, `round ${i + 1}: no window before closing (${JSON.stringify(copies())})`); break; }
    await sleep(1500); // the page is ready for closing
    const wait = delays[i % delays.length];
    closeWin(shown.pid);
    await sleep(wait);
    const forwarder = start(data, env);
    const back = await until(() => { const c = copies(); const v = c.filter((x) => x.visible && x.pid !== shown.pid); return v.length === 1 && !c.some((x) => x.pid === shown.pid) ? v[0] : null; }, 25000);
    const how = !back ? '' : back.pid === forwarder.pid ? 'its own copy' : back.cmd.includes('--after') ? 'reopened by the closing copy' : 'another copy';
    if (how === 'reopened by the closing copy') caught++;
    say(!!back, `round ${i + 1}: started ${wait} ms after closing -> ${back ? 'window shown, ' + how : 'NO WINDOW (' + JSON.stringify(copies()) + ')'}`);
    if (!back) break;
    const extra = copies().length;
    if (extra !== 1) say(false, `round ${i + 1}: ${extra} copies running`);
  }
  console.log(`${caught} of ${rounds} starts met the closing copy and were reopened.`);
  await stopAll();
}
// D
{
  const data = join(root, 'both'); mkdirSync(data, { recursive: true });
  const env = { HIZOU_TEST_SINGLE: '1' };
  for (let i = 0; i < rounds; i++) {
    start(data, env); start(data, env);
    const one = await until(() => { const c = copies(); return c.length === 1 && c[0].visible ? c[0] : null; }, 25000);
    await sleep(1000);
    const c = copies();
    say(!!one && c.length === 1, `both at once, round ${i + 1}: ${one && c.length === 1 ? 'one window' : 'NOT ONE (' + JSON.stringify(c) + ')'}`);
    await stopAll();
    if (!one) break;
  }
}
console.log(fails ? `${fails} failed` : 'All good');
process.exit(fails ? 1 : 0);
