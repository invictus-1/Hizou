// Really installs Hizou from "Hizou Setup.exe", opens it, then uninstalls it again, with pictures of
// each screen. Uses a throwaway library. Refuses to run if Hizou is already installed.
//   node tests/setup.mjs <work folder>
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { launch, sleep } from './drive.mjs';

const work = resolve(process.argv[2]);
mkdirSync(work, { recursive: true });
const dir = join(process.env.LOCALAPPDATA, 'Programs', 'Hizou');
const library = join(process.env.APPDATA, 'Hizou');
const startLink = join(process.env.APPDATA, 'Microsoft/Windows/Start Menu/Programs/Hizou.lnk');
const key = String.raw`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Hizou`;
const registered = () => spawnSync('reg', ['query', key]).status === 0;
const running = () => execFileSync('tasklist', ['/fo', 'csv', '/nh']).toString().toLowerCase().includes('"hizou.exe"');
const sha = (f) => createHash('sha256').update(readFileSync(f)).digest('hex');
assert(!existsSync(dir) && !registered(), 'Hizou is already installed, so this test would remove it');
const hadLibrary = existsSync(library);

const port = 9334;
const open = (exe, args = []) => launch(join(work, 'setup-lib'), { exe, port, args, env: { WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}` } });
const step = (s) => console.log('ok  ' + s);

let s = await open('Hizou Setup.exe');
for (const ms of [150, 700, 250, 2200]) { await sleep(ms); await s.shot(join(work, `setup-1-intro-${performance.now() | 0}.png`)); }
const t = performance.now();
await s.run(`document.getElementById('btnInstall').click()`);
await sleep(2600); await s.shot(join(work, 'setup-2-working.png'));
await s.until(`document.querySelector('#s-done.on, #s-error.on')`, 60000);
assert.equal(await s.run(`return document.querySelector('.screen.on').id + document.getElementById('errText').textContent`), 's-done');
console.log(`    installed in ${((performance.now() - t) / 1000).toFixed(1)} s`);
await sleep(450); await s.shot(join(work, 'setup-3-burst.png'));
await sleep(1200); await s.shot(join(work, 'setup-3-done.png'));
assert.equal(sha(join(dir, 'Hizou.exe')), sha('src-tauri/target/release/hizou.exe'));
assert.equal(sha(join(dir, 'libmpv-2.dll')), sha('vendor/mpv/libmpv-2.dll'));
assert.equal(sha(join(dir, 'player/player.lua')), sha('src-tauri/player/player.lua'));
assert.deepEqual(readdirSync(dir).sort(), ['Hizou.exe', 'Hizou Rescue.exe', 'Uninstall Hizou.exe', 'libmpv-2.dll', 'player', 'onnxruntime.dll', 'DirectML.dll', 'msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll', 'world.txt', 'licenses'].sort());
assert(existsSync(startLink) && registered());
step(`installed, uninstaller is ${(statSync(join(dir, 'Uninstall Hizou.exe')).size / 1048576).toFixed(1)} MB`);

await s.run(`document.getElementById('btnLaunch').click()`).catch(() => {});
for (let i = 0; i < 60 && !running(); i++) await sleep(100);
assert(running()); step('the Open Hizou button starts it');
await sleep(2500);
const inUse = spawnSync(join(dir, 'Uninstall Hizou.exe'), ['--uninstall', '--silent']);
assert.equal(inUse.status, 1); assert(existsSync(join(dir, 'Hizou.exe'))); step('refuses to uninstall while Hizou is open');
assert.equal(spawnSync(resolve('Hizou Setup.exe'), ['--silent']).status, 1); step('refuses to update while Hizou is open');
spawnSync('taskkill', ['/im', 'Hizou.exe', '/f', '/t']); await sleep(1200);
assert.equal(spawnSync(resolve('Hizou Setup.exe'), ['--silent']).status, 0); step('updates over itself');

s = await open(join(dir, 'Uninstall Hizou.exe'), ['--uninstall']);
await sleep(2600); await s.shot(join(work, 'setup-4-confirm.png'));
await s.run(`document.getElementById('btnRemove').click()`);
await s.until(`document.querySelector('#s-removed.on, #s-error.on')`, 30000);
await sleep(250); await s.shot(join(work, 'setup-5-closing.png'));
await sleep(1600); await s.shot(join(work, 'setup-5-removed.png'));
assert(await s.run(`return !!document.querySelector('#s-removed.on')`));
await s.run(`document.querySelector('#s-removed [data-act=close]').click()`).catch(() => {});
for (let i = 0; i < 150 && existsSync(dir); i++) await sleep(100);
assert(!existsSync(dir) && !existsSync(startLink) && !registered()); step('uninstalled, nothing left behind');
assert.equal(existsSync(library), hadLibrary); step('the real library folder was not touched');
assert.deepEqual(s.errors, []);
process.exit(0);
