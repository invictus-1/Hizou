// Times startup, sorting and searching on a big library: node tests/speed.mjs <data folder>
import { launch, sleep } from './drive.mjs';
const h = await launch(process.argv[2]);
await h.until(`document.querySelector('.hz-n') && !/^0 /.test((() => { const b = [...document.querySelectorAll('.hz-side button')].find((b) => b.querySelector('span')?.textContent === 'Images'); if (b && document.querySelectorAll('.hz-card').length < 6) b.click(); return document.querySelector('.hz-n').textContent; })())`);
await h.until(`document.querySelectorAll('.hz-card').length > 5`);
console.log('start to library on screen', Math.round(performance.now() - h.started), 'ms');
await sleep(1500);
console.log(await h.run(`
  const frame = () => new Promise((r) => requestAnimationFrame(() => setTimeout(r)));
  const time = async (f) => { const t = performance.now(); f(); await frame(); await frame(); return Math.round(performance.now() - t) + ' ms'; };
  const set = (el, v, ev) => { Object.getOwnPropertyDescriptor(el.constructor.prototype, 'value').set.call(el, v); el.dispatchEvent(new Event(ev, { bubbles: true })); };
  const nav = (n) => [...document.querySelectorAll('.hz-side button')].find((b) => b.querySelector('span')?.textContent === n).click();
  const out = {};
  out['open Images'] = await time(() => nav('Images'));
  out.files = document.querySelector('.hz-n').textContent;
  for (const s of ['name', 'created', 'modified', 'size']) out['sort by ' + s] = await time(() => set(document.querySelector('.hz-pick select'), s, 'change'));
  out.search = await time(() => set(document.querySelector('.hz-search input'), '77', 'input'));
  out['open Videos'] = await time(() => nav('Videos'));
  nav('Images'); await frame(); await frame();
  const el = document.querySelector('.hz-scroll'), gaps = []; let last = performance.now();
  for (let i = 0; i < 120; i++) { el.scrollTop += 900; await new Promise(requestAnimationFrame); const n = performance.now(); gaps.push(n - last); last = n; }
  gaps.sort((a, b) => a - b);
  out['fast scroll, typical frame'] = gaps[60].toFixed(1) + ' ms'; out['fast scroll, worst 5%'] = gaps[114].toFixed(1) + ' ms';
  return JSON.stringify(out, null, 1);`));
console.log('errors', h.errors.length);
await h.close();
process.exit(0);
