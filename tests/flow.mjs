// The flowing layout: shapes, edges, arrow keys, and staying where you were when the view changes.
// node tests/flow.mjs <data folder another test left, with pictures of different shapes>
import { launch, sleep } from './drive.mjs';
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const h = await launch(process.argv[2]);
const view = async (n) => { await h.run(`document.querySelector('[aria-label^="${n}"]').click()`); await sleep(500); };
const cards = () => h.run(`const s = document.querySelector('.hz-scroll').getBoundingClientRect(); return [...document.querySelectorAll('.hz-card')].map((c) => { const p = c.querySelector('.hz-pic').getBoundingClientRect(), i = c.querySelector('img'); return { i: +c.dataset.i, x: p.x - s.x, y: p.y - s.y, w: p.width, h: p.height, nat: i?.naturalWidth ? i.naturalWidth / i.naturalHeight : 0, wide: document.querySelector('.hz-scroll').clientWidth, tall: s.height }; }).sort((a, b) => a.i - b.i)`);
const focus = () => h.run(`const c = document.querySelector('.hz-card.hz-focus, .hz-line.hz-focus'); return c ? +c.dataset.i : -1`);
try {
  await h.until(`document.querySelectorAll('.hz-side button').length > 5 && !document.querySelector('.wg')`, 60000); await sleep(1500);
  if (await h.run(`return !!document.querySelector('.hm')`)) { await h.key('Escape', 'Escape', 27); await sleep(400); }
  await h.run(`[...document.querySelectorAll('.hz-side button')].find((b) => b.querySelector('span')?.textContent === 'Images').click()`); await sleep(500);
  await view('Flow'); await h.run(`document.querySelector('.hz-scroll').scrollTop = 0`); await sleep(3500); // new covers settle into their shapes
  const all = await cards(), rows = Object.values(Object.groupBy(all, (c) => Math.round(c.y)));
  const full = rows.slice(0, -1);
  check('rows reach both edges', full.length > 0 && full.every((r) => Math.abs(r[0].x - 16) < 2 && Math.abs(r.at(-1).x + r.at(-1).w - (r[0].wide - 16)) < 2), `${rows.length} rows`);
  check('one height per row, different widths', full.every((r) => r.every((c) => Math.abs(c.h - r[0].h) < 1)) && new Set(all.map((c) => Math.round(c.w / c.h * 10))).size > 1);
  const off = all.filter((c) => c.nat > 0.65 && c.nat < 3 && Math.abs(c.w / c.h / c.nat - 1) > 0.03);
  check('pictures keep their shape', !off.length, off.slice(0, 3).map((c) => `${c.i}: ${(c.w / c.h).toFixed(2)} for ${c.nat.toFixed(2)}`).join(', '));
  await h.key('Home', 'Home', 36); await h.key('ArrowRight', 'ArrowRight', 39); await sleep(200);
  check('right goes to the next one', (await focus()) === 1, await focus());
  await h.key('ArrowDown', 'ArrowDown', 40); await sleep(200);
  const down = await focus(), a = all.find((c) => c.i === 1), b = (await cards()).find((c) => c.i === down);
  check('down goes to what is below', b && rows[1].some((c) => c.i === down) && rows[1].every((c) => Math.abs(c.x + c.w / 2 - a.x - a.w / 2) >= Math.abs(b.x + b.w / 2 - a.x - a.w / 2) - 1), down);
  await h.key('ArrowUp', 'ArrowUp', 38); await sleep(200);
  check('up goes back to the first row', rows[0].some((c) => c.i >= 0) && rows[0].map((c) => c.i).includes(await focus()), await focus());
  await h.key('End', 'End', 35); await sleep(500);
  const end = await focus();
  for (const v of ['Grid', 'List', 'Flow']) {
    await view(v);
    check(`${v} keeps your place`, await h.run(`const s = document.querySelector('.hz-scroll').getBoundingClientRect(), c = document.querySelector('[data-i="${end}"]')?.getBoundingClientRect(); return !!c && c.bottom > s.top && c.top < s.bottom`));
  }
  check('no errors', !h.errors.filter((e) => !/Failed to load resource/.test(e)).length, h.errors.slice(0, 2).join(' | '));
} catch (e) { fails++; console.log('FAIL', e.message); }
await h.close();
console.log(fails ? `${fails} failed` : 'All good');
process.exit(fails ? 1 : 0);
