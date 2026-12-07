// The doors and the home page, on a library another test left: node tests/home.mjs <data folder> <folder for pictures>
import { launch, sleep } from './drive.mjs';
const [data, out] = process.argv.slice(2);
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const h = await launch(data);
const has = (sel) => h.run(`return !!document.querySelector(${JSON.stringify(sel)})`);
const title = () => h.run(`return document.querySelector('.hz-trail').textContent`);
const size = (width, height) => h.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
const theme = (t) => h.run(`document.documentElement.dataset.theme=${JSON.stringify(t)}`);
try {
  await h.until(`document.querySelector('.hm-gate')`);
  console.log('     doors on screen after', Math.round(performance.now() - h.started), 'ms');
  await h.shot(out + '/h1-shut.png');
  await h.until(`document.querySelector('.hm-gate.open')`); await sleep(350);
  await h.shot(out + '/h2-opening.png');
  await h.until(`!document.querySelector('.hm-gate')`); await sleep(900);
  check('home page with six doors', (await h.run(`return document.querySelectorAll('.hm-door').length`)) === 6);
  check('the library behind it is out of reach', await h.run(`return document.querySelector('.hz-app').inert`));
  check('no covers on it', !(await has('.hm img')));
  check('update button', await h.run(`return /Check for updates|Update to/.test(document.querySelector('.hm-update')?.textContent)`));
  if (await h.run(`return [...document.querySelectorAll('.hm-floor button')].some((b) => /Unlock/.test(b.textContent))`)) {
    await h.run(`[...document.querySelectorAll('.hm-floor button')].find((b) => /Unlock/.test(b.textContent)).click()`); await sleep(300);
    await h.send('Input.insertText', { text: '13' }); await h.key('5', 'Digit5', 53); await sleep(200);
    check('a PIN can be typed without going through a door', !(await has('.hm.going')));
    await h.run(`document.querySelector('input[name=pin]').value = '2468'`); await h.shot(out + '/h0-pin.png');
    await h.run(`document.querySelector('form').requestSubmit()`); await sleep(1200);
    check('unlocks from the home page', !(await has('input[name=pin]')) && (await has('.hm')));
  }
  const r = JSON.parse(await h.run(`const r=document.querySelectorAll('.hm-frame')[3].getBoundingClientRect(); return JSON.stringify([r.x+r.width/2,r.y+r.height/2])`));
  await h.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: r[0], y: r[1] }); await sleep(700);
  await h.shot(out + '/h3-home.png');
  for (const [w, t, name] of [[[760, 480], 'dark', 'h4-small'], [[1280, 720], 'light', 'h5-light'], [[1920, 1080], 'plum', 'h6-plum']]) { await size(...w); await theme(t); await sleep(400); await h.shot(`${out}/${name}.png`); }
  await h.send('Emulation.clearDeviceMetricsOverride'); await theme('dark'); await sleep(300);
  await h.run(`document.querySelectorAll('.hm-door')[1].click()`); await sleep(620);
  await h.shot(out + '/h7-through.png');
  await h.until(`!document.querySelector('.hm')`);
  check('a door leads to its page', (await title()).startsWith('Images'), await title());
  await h.shot(out + '/h8-images.png');
  await h.run(`document.querySelector('.hz-home').click()`); await sleep(300);
  check('Home goes back', await has('.hm'));
  await h.key('5', 'Digit5', 53); await h.until(`!document.querySelector('.hm')`);
  check('number keys work', (await title()).startsWith('Folders'), await title());
  await h.run(`document.querySelector('.hz-home').click()`); await sleep(200);
  await h.key('Escape', 'Escape', 27); await sleep(200);
  check('Esc goes back to where you were', !(await has('.hm')) && (await title()).startsWith('Folders'));
  await h.run(`setTimeout(() => window.__TAURI_INTERNALS__.invoke('remap'), 50)`); await sleep(1500);
  check('no doors when a folder is added', (await has('.hz-side')) && !(await has('.hm')) && !(await has('.hm-gate')));
  check('no errors', !h.errors.length, h.errors.slice(0, 3).join(' | '));
} catch (e) { fails++; console.log('FAIL', e.message); }
await h.close();
console.log(fails ? `${fails} failed` : 'All good');
process.exit(fails ? 1 : 0);
