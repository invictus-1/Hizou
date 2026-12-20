// The wall and the strip of little pictures on the phone. Run as
//   node tests/wall-phone.mjs <folder with the phone helpers pd.mjs and own2.mjs> <folder with made-up clips>
// With made-up videos and real touches, in "Hizou test" only.
import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
const at = (f) => import(pathToFileURL(join(process.argv[2], f)));
const { ready, open, ok, end, T, sleep, adb } = await at('own2.mjs');
const { swipe, key, shot } = await at('pd.mjs');
const D = `${T}/Wall ${Date.now()}`, clips = readdirSync(process.argv[3]).filter((f) => f.endsWith('.mp4'));
console.log('waiting for the phone'); await ready(900000); console.log('the phone is ready');
let p = await open();
try {
  // The clips stay on the phone for the next time: making their previews takes minutes.
  if (!(await p.invoke('phone_own')).folders.some((f) => f.path.startsWith(T + '/Wall'))) {
    adb('shell', `mkdir -p "${D}"`); adb('push', ...clips.map((f) => join(process.argv[3], f)), D);
    await p.invoke('phone_add', { paths: [D] }); await p.invoke('phone_look');
  }
  const mine = async () => (await p.invoke('library')).rows.filter((r) => clips.includes(r[5]) && !r[11]);
  let n = []; for (let i = 0; i < 400; i++) { n = await mine(); if (n.length >= clips.length && n.filter((r) => r[21] & 4 || r[22] & 4).length >= clips.length) break; await sleep(1500); }
  console.log(n.length, 'videos,', n.filter((r) => r[21] & 4 || r[22] & 4).length, 'with pictures from all through them;', JSON.stringify(n[0]));
  await p.run('setTimeout(()=>location.reload(),50)'); await sleep(2500); p.close(); p = await open();
  if (!(await p.run(`return !!document.querySelector('.ph-cell')`)) && (await p.run(`return !!document.querySelector('.hm-door')`))) { await p.press('.hm-door:nth-child(1)'); await sleep(1500); }
  await p.until(`document.querySelectorAll('.ph-cell').length > 3`);
  const live = () => p.run(`const a=[...document.querySelectorAll('.hz-live')]; return {films:a.filter(e=>e.tagName==='VIDEO').length,sheets:a.filter(e=>e.tagName!=='VIDEO').length,cells:document.querySelectorAll('.ph-cell').length}`);
  const fps = (ms) => p.run(`return await new Promise(ok=>{const g=[];let l=performance.now(),s=l;const f=()=>{const n=performance.now();g.push(n-l);l=n;if(n-s<${ms})requestAnimationFrame(f);else{g.sort((a,b)=>a-b);ok({fps:Math.round(1000*g.length/(n-s)),p95:Math.round(g[Math.floor(g.length*.95)]),worst:Math.round(g.at(-1))})}};requestAnimationFrame(f)})`);
  const [w, h] = JSON.parse(await p.run('return JSON.stringify([innerWidth*devicePixelRatio,innerHeight*devicePixelRatio])'));
  const scrolling = async () => { const f = fps(4200); await sleep(150); for (const up of [1, 1, 0, 0, 1, 0]) { swipe(w / 2, h * (up ? 0.75 : 0.35), w / 2, h * (up ? 0.35 : 0.75), 260); await sleep(120); } return f; };
  const still = await live(); ok('no wall unless asked', !still.films && !still.sheets, JSON.stringify(still));
  console.log('covers, scrolling', JSON.stringify(await scrolling()));

  await p.press('[aria-label="Sort and filter"]'); await sleep(700); await p.press('All move at once'); await sleep(500); shot('w1-switch'); key('KEYCODE_BACK'); await sleep(2500);
  const on = await live(); ok('the wall: all in sight move', on.films + on.sheets >= 4, JSON.stringify(on));
  const face = () => p.run(`return [...document.querySelectorAll('.hz-live')].map(e=>(e.currentTime??0)+getComputedStyle(e).backgroundPosition+getComputedStyle(e).transform+e.style.cssText).join('|')`);
  const a = await face(); await sleep(2600); ok('and go on', a !== (await face()));
  console.log('the wall, standing', JSON.stringify(await fps(3000)), 'scrolling', JSON.stringify(await scrolling())); shot('w2-wall');

  const id = await p.run(`const c=[...document.querySelectorAll('.ph-cell')].find(c=>{const r=c.getBoundingClientRect();return r.top>90&&r.bottom<innerHeight-90}); return c.dataset.file`);
  await p.press(`[data-file="${id}"]`); await p.until(`document.querySelector('.ph-player')`); await sleep(1200);
  if (!(await p.run(`return !document.querySelector('.ph-player.bare')`))) await p.press('.ph-player');
  await p.until(`document.querySelector('.ph-scenes button')`, 8000).catch(() => {});
  const many = await p.run(`return document.querySelectorAll('.ph-scenes button').length`); ok('the strip is there', many > 3, many); shot('w3-strip');
  const goal = await p.run(`const b=[...document.querySelectorAll('.ph-scenes button')].find(b=>{const r=b.getBoundingClientRect();return r.left>innerWidth*.62&&r.right<innerWidth}); if(!b)return''; b.id='goal'; return b.getAttribute('aria-label')`);
  if (goal) { await p.press('#goal'); await sleep(700); const now = await p.run(`return Number(document.querySelector('.ph-line').getAttribute('aria-valuenow'))`), want = goal.match(/(\d+):(\d+)/); ok('a tap on a picture goes there', Math.abs(now - (want[1] * 60 + +want[2])) <= 2, `${goal}, now at ${now}`); }
  else ok('a picture to tap', false);
  key('KEYCODE_BACK'); await sleep(2200); const back = await live(); ok('the wall goes on afterwards', back.films + back.sheets >= 4, JSON.stringify(back));
  await p.press('[aria-label="Sort and filter"]'); await sleep(700); await p.press('Show their cover'); await sleep(400); key('KEYCODE_BACK'); await sleep(1200);
  const off = await live(); ok('switched off again', !off.films && !off.sheets, JSON.stringify(off));
  ok('no errors in the page', !p.errors.filter((e) => /Error/.test(e) && !/ERR_|Failed to load/.test(e)).length, p.errors.slice(0, 3).join(' | '));
} catch (e) { ok('it ran to the end', false, e.stack); try { shot('w-failed'); } catch {} }
p.close(); end();
