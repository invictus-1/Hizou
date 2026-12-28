// How long going to another tab takes on a PC that's full, on made-up films only: node tests/tab-speed.mjs <work folder> [most ms]
// Every thread of the processor gets a program that only uses it up, for about half a minute, and something keeps writing
// to the same drive. So only while nobody works on the PC. (Holding Hizou to two threads instead was no fair test: the
// graphics driver ties its helpers to certain ones, and with only two the engine stood in their way for 20 seconds.)
// HZ_SAY=1 says what the engine did in every change that took over two seconds, HZ_EXE takes another Hizou.
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync } from 'node:fs';
import { connect } from 'node:net';
import { cpus } from 'node:os';
import { join, resolve } from 'node:path';
import { launch, sleep, soon } from './drive.mjs';

const work = resolve(process.argv[2]), most = +(process.argv[3] ?? 0), data = join(work, 'data'), vids = join(work, 'vids');
for (const d of [data, vids]) mkdirSync(d, { recursive: true });
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const FILMS = [['one', '1920x1080', 440], ['two', '1920x1080', 550], ['three', '3840x2160', 660]];
for (const [name, size, hz] of FILMS) if (!existsSync(join(vids, name + '.mp4'))) execFileSync('ffmpeg', ['-v', 'error', '-y', '-f', 'lavfi', '-i', `testsrc2=s=${size}:r=25:d=40`, '-f', 'lavfi', '-i', `sine=f=${hz}:r=48000:d=40`,
  '-threads', '6', '-c:v', 'libx264', '-preset', 'ultrafast', '-pix_fmt', 'yuv420p', '-g', '100', '-c:a', 'aac', join(vids, name + '.mp4')]);

const h = await launch(data, process.env.HZ_EXE ? { exe: process.env.HZ_EXE } : {}), helpers = [];
const end = () => { for (const p of helpers.splice(0)) p.kill(); };
process.on('exit', end);
try {
  if (!(await h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).rows`)).length) await h.invoke('add_root', { path: vids, private: false });
  const rows = () => h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).rows`);
  await soon(async () => (await rows()).filter((r) => r[0]).length === 3, 60000);
  await soon(() => h.run(`return !(await window.__TAURI_INTERNALS__.invoke('library')).busy`), 20000);
  await sleep(4000); // (the little pictures are made)
  const all = await rows(), id = (n) => all.find((r) => r[5] === n + '.mp4')[0];
  await h.invoke('set_tabs_wait', { on: process.env.TABS_WAIT === '1' });
  for (const [n] of FILMS) await h.invoke('play', { queue: [id(n)], at: 0, from: 5, place: n === 'one' ? 'front' : 'behind' });
  await h.plays('one.mp4');

  // What the engine says, with the time.
  const said = [];
  const line = connect(`\\\\.\\pipe\\hizou-test-${h.port}`); let rest = '';
  line.on('data', (d) => { const l = (rest + d).split('\n'); rest = l.pop(); for (const x of l) { const v = JSON.parse(x); if (v.event) said.push([performance.now(), v.event, v]); } });
  // With HZ_SAY=1: what it did in every change that took over two seconds.
  if (process.env.HZ_SAY) line.write('{"command":["request_log_messages","debug"]}\n');
  await sleep(500);
  const tour = async (what, times, ms = 60000) => {
    const starts = [], shows = [], began = Date.now();
    for (let i = 0; i < times && Date.now() - began < ms; i++) {
      await sleep(1300); said.length = 0;
      const t = performance.now(); line.write('{"command":["keypress","Ctrl+TAB"]}\n');
      const first = (e) => said.find((x) => x[1] === e)?.[0];
      if (!await soon(() => first('playback-restart'), 30000)) { check('a tab opened', false); break; }
      if (process.env.HZ_SAY && first('playback-restart') - t > 2000) { let was = t; for (const [at, e, v] of said) { if (at - was > 150) console.log(`   -- ${Math.round(at - was)} ms nothing`); if (e !== 'log-message' || at - was > 150 || at - t < 100) console.log(`   ${Math.round(at - t)} ${e} ${v.prefix ?? ''} ${(v.text ?? '').trim().slice(0, 150)}`); was = at; } }
      starts.push(Math.round(first('start-file') - t)); shows.push(Math.round(first('playback-restart') - t));
    }
    const mid = (l) => [...l].sort((a, b) => a - b)[l.length >> 1];
    console.log(`${what}: until Hizou let the engine go ${mid(starts)} ms (worst ${Math.max(...starts)}), until the picture is there ${mid(shows)} ms (worst ${Math.max(...shows)})  ${shows.join(' ')}`);
    return { starts, shows };
  };
  await tour('a quiet PC', 4);
  const until = `const end=Date.now()+30000;`;
  for (let i = 0; i < cpus().length; i++) helpers.push(spawn(process.execPath, ['-e', `${until}while(Date.now()<end);`], { stdio: 'ignore' }));
  const write = `${until}const fs=require('fs'),b=Buffer.alloc(8<<20,7);const f=fs.openSync(process.argv[1],'w');let n=0;const go=()=>{if(Date.now()>end)return;fs.writeSync(f,b,0,b.length,(n++%8)*b.length);fs.fsyncSync(f);setTimeout(go,10)};go()`;
  for (let i = 0; i < 4; i++) helpers.push(spawn(process.execPath, ['-e', write, join(data, `busy${i}.bin`)], { stdio: 'ignore' }));
  // The graphics card too: something heavy to work out.
  for (let i = 0; i < +(process.env.HZ_GPU ?? 1); i++) helpers.push(spawn('ffmpeg', ['-v', 'error', '-init_hw_device', 'vulkan=v', '-filter_hw_device', 'v', '-re', '-f', 'lavfi', '-i', 'testsrc2=s=2560x1440:r=60:d=30', '-vf', 'format=yuv420p,hwupload,nlmeans_vulkan=r=15', '-f', 'null', '-'], { stdio: 'ignore' }));
  const over = setTimeout(end, 32000);
  await sleep(3000);
  const full = await tour('a full PC', 12, 30000);
  clearTimeout(over);
  end();
  if (most) check(`Hizou itself needs less than ${most} ms on a full PC`, full.starts.sort((a, b) => a - b)[full.starts.length >> 1] < most);
  check('no errors', h.errors.length === 0, h.errors.join(' | '));
} catch (e) { check('ran to the end', false, e.stack); }
end();
await h.close();
process.exit(fails ? 1 : 0);
