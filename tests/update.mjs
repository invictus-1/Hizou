// Updates a throwaway copy of Hizou from its real GitHub release: pretends to be an old version,
// checks, downloads, installs and opens again. Never touches the installed Hizou or its library.
//   node tests/update.mjs <new work folder>
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, statSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { launch, PORT, sleep } from './drive.mjs';

const work = resolve(process.argv[2]), dir = join(work, 'app'), data = join(work, 'lib'), pics = join(work, 'pics');
for (const d of [dir, data, pics]) mkdirSync(d, { recursive: true });
const env = { HIZOU_TEST_INSTALL: dir, HIZOU_TEST_VERSION: '0.0.1' };
const exe = join(dir, 'Hizou.exe');
assert.equal(spawnSync(resolve('Hizou Setup.exe'), ['--silent'], { env: { ...process.env, ...env } }).status, 0);
const before = statSync(exe).mtimeMs;

let a = await launch(data, { exe, env });
await a.until(`window.__TAURI_INTERNALS__`);
await a.invoke('add_root', { path: pics });
await a.close();
a = await launch(data, { exe, env });
await a.until(`document.querySelector('.hz-update')`, 120000);
console.log('ok  found and downloaded by itself:', await a.run(`return document.querySelector('.hz-update').textContent`), readdirSync(join(data, 'update')));
await a.run(`[...document.querySelectorAll('.hz-foot .hz-nav')].find((b) => b.textContent === 'Settings').click()`);
await sleep(400);
await a.run(`[...document.querySelectorAll('h2')].find((h) => h.textContent === 'Updates').scrollIntoView()`);
await a.shot(join(work, 'settings.png'));
await a.run(`document.querySelector('.hz-update').click()`);
for (let i = 0; i < 100 && a.app.exitCode == null; i++) await sleep(100);
assert(a.app.exitCode != null); console.log('ok  closed for the update');
const up = () => fetch(`http://127.0.0.1:${PORT}/json`).then((r) => r.json(), () => []);
let pages = [];
for (let i = 0; i < 300 && !pages.length; i++) { await sleep(100); pages = await up(); }
assert(pages.length && existsSync(exe) && statSync(exe).mtimeMs > before); console.log('ok  installed and opened again');
assert.deepEqual(a.errors, []);
// Close the copy that opened itself, and only that one.
spawnSync('powershell', ['-NoProfile', '-Command', 'Get-Process Hizou -ErrorAction SilentlyContinue | Where-Object Path -eq $env:HIZOU_EXE | Stop-Process -Force'], { env: { ...process.env, HIZOU_EXE: exe } });
process.exit(0);
