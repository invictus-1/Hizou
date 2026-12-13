// The problem log in the real app: node tests/problems.mjs <empty work folder>
// Makes things go wrong with made-up names and passwords, then looks for those in everything the log wrote,
// with and without Maximum security. Windows open. Needs ffmpeg for one video.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { launch, sleep } from './drive.mjs';

const work = resolve(process.argv[2]), data = join(work, 'data'), vids = join(work, 'plum wedding'), vault = join(work, 'vault'), log = join(data, 'Problems');
for (const d of [data, vids, vault]) mkdirSync(d, { recursive: true });
execFileSync('ffmpeg', ['-v', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=s=640x360:r=25:d=4', '-c:v', 'libx264', '-pix_fmt', 'yuv420p', join(vids, 'zebra lantern.mp4')]);
writeFileSync(join(vids, 'quartz heron.mp4'), 'no video at all '.repeat(4000));
const WORD = 'copper owl 7421', WRONG = 'velvet drum 9933', PRIVATE = ['plum', 'wedding', 'zebra', 'lantern', 'quartz', 'heron', 'copper', 'owl', '7421', 'velvet', 'drum', '9933', process.env.USERNAME, '.mp4'];
const secret = (text) => PRIVATE.filter((w) => w && text.toLowerCase().includes(w.toLowerCase()));
const walk = (dir) => readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)]));
const written = () => (existsSync(log) ? walk(log) : []).map((f) => readFileSync(f, 'utf8')).join('\n');

let fails = 0, h;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${ok ? '' : extra}`); if (!ok) fails++; };
const idle = async (ms = 60000) => { await sleep(300); for (const t = Date.now(); Date.now() - t < ms; await sleep(200)) if (!(await h.invoke('vault_status')).running) { await sleep(500); return; } throw new Error('A job took too long'); };
const entries = async () => (await h.invoke('problem_log')).list;
const codes = async () => (await entries()).map((e) => e.code).sort((a, b) => a - b).join();
const refused = (cmd, a) => h.run(`try{await window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)},${JSON.stringify(a)});return ''}catch(e){return String(e)}`);
const rows = async () => (await h.invoke('library')).rows;
/** Things that go wrong: a file that is no video, and an error in the page that quotes a name. */
const trouble = async () => {
  const bad = (await rows()).find((r) => r[5] === 'quartz heron.mp4'), good = (await rows()).find((r) => r[5] === 'zebra lantern.mp4');
  await h.run(`setTimeout(()=>{throw new Error('plum wedding zebra lantern')},10); setTimeout(()=>{null['quartz heron copper owl 7421']},20); Promise.reject(new Error('velvet drum 9933'))`); await sleep(700);
  return refused('play', { queue: [(bad ?? good)[0]], at: 0, from: 0, place: 'front' });
};
try {
  h = await launch(data);
  await h.until(`document.querySelector('.hz-welcome')`);
  check('it starts empty and is on', (await h.invoke('problem_log')).on && !(await entries()).length);
  await h.run(`localStorage.setItem('hizou.home','false')`);
  await h.invoke('add_root', { path: vids }); await h.run(`setTimeout(()=>window.__TAURI_INTERNALS__.invoke('remap'),50)`);
  await h.until(`document.querySelectorAll('.hz-card').length >= 1 && !document.querySelector('.hz-job')`, 60000); await sleep(1000);
  // (The file that is no video may not be in the library. Then one that has just gone away.)
  const listed = (await rows()).some((r) => r[5] === 'quartz heron.mp4');
  console.log('     the broken file is ' + (listed ? '' : 'not ') + 'in the library');
  check('a broken video is refused', /can't play|isn't there/.test(await trouble()));
  let report = (await h.invoke('problem_log')).report; console.log(report.replace(/^/gm, '     | '));
  check('noted: the video and the page', /21/.test(await codes()) && /(^|,)3(,|$)/.test(await codes()), await codes());
  check('no name, password or time in the report', !secret(report).length && !/\d\d:\d\d/.test(report), secret(report).join());
  check('nor in what it wrote', written().length > 50 && !secret(written()).length, secret(written()).join());

  // Wrong passwords and the gate leave no trace
  await h.invoke('gate_set', { old: '', new: WORD });
  const before = (await h.invoke('problem_log')).report;
  for (let i = 0; i < 3; i++) await refused('gate_enter', { password: WRONG });
  await refused('vault_off', { password: WRONG });
  check('wrong passwords are not noted', before === (await h.invoke('problem_log').catch(() => ({ report: before }))).report);

  // Ended from outside
  await h.close(); await sleep(800); h = await launch(data); await sleep(1500);
  if (await h.run(`return !!document.querySelector('#wl-field')`)) await h.invoke('gate_enter', { password: WORD });
  await sleep(800); check('ended from outside: noted once', (await codes()).split(',').filter((c) => c === '2').length === 1, await codes());
  await h.run(`setTimeout(()=>location.reload(),50)`); await sleep(2500);

  // Maximum security: the list goes inside, and no readable trace stays
  const n = (await entries()).length;
  await h.invoke('vault_confirm', { recovery: await h.invoke('vault_begin', { password: WORD }) }); await idle();
  check('the folder is gone', !existsSync(log), existsSync(log) ? readdirSync(log).join() : '');
  check('the list came along', (await entries()).length === n && n > 0, `${n} ${(await entries()).length}`);
  await trouble();
  const traces = () => walk(data).filter((f) => !/EBWebView/.test(f)).filter((f) => { const b = readFileSync(f); return b.includes('Problem log of') || b.includes("couldn't be opened") || b.includes('trouble.rs'); });
  check('nothing of it is readable on the disk', !traces().length && !existsSync(log), traces().join());
  await h.close(); await sleep(800); h = await launch(data); await h.until(`document.querySelector('#wl-field')`);
  for (let i = 0; i < 3; i++) await refused('gate_enter', { password: WRONG });
  const shut = await refused('problem_log', {}); console.log('     before the password: ' + (shut || JSON.stringify(await h.invoke('problem_log'))));
  check('before the password it tells nothing', shut !== '' || !(await entries()).length);
  check('and writes nothing', !existsSync(log) && !traces().length, traces().join());
  await h.invoke('gate_enter', { password: WORD }); await sleep(2500);
  check('after it the list is back', (await entries()).length >= n, await codes());
  report = (await h.invoke('problem_log')).report; check('still nothing private', !secret(report).length && !/\d\d:\d\d/.test(report) && !/password|vault|hidden|private|encrypt/i.test(report), report);

  // The page, with a real click
  await h.run(`setTimeout(()=>location.reload(),50)`); await sleep(2500);

  // Off, on, empty; and without Maximum security again
  check('"Delete all" empties it', (await h.invoke('problem_clear')) && !(await entries()).length);
  await trouble(); check('it goes on afterwards', (await entries()).length > 0);
  check('off', (await h.invoke('problem_record', { on: false })) && !(await h.invoke('problem_log')).on && !(await entries()).length);
  await trouble(); check('nothing is noted while it is off', !(await entries()).length);
  await h.invoke('problem_record', { on: true }); await trouble(); const last = (await entries()).length;
  await h.invoke('vault_off', { password: WORD }); await idle().catch(() => {}); await sleep(2500);
  check('decrypted: back in its folder', existsSync(join(log, 'problems.txt')) && (await entries()).length >= last && !secret(written()).length, `${existsSync(log)} ${await codes()}`);
  check('and out of the database', !walk(data).filter((f) => /auto\.db/.test(f)).some((f) => readFileSync(f).includes('Problem log of')));
} catch (e) { console.log('FAIL', e.stack ?? e); fails++; } finally { await h?.close(); }
console.log(fails ? `${fails} failed` : 'all good');
process.exit(fails ? 1 : 0);
