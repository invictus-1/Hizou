// New files show at once, and who may take screenshots, with made-up files in "Hizou test photos/Round A". Run as
//   node tests/shots-phone.mjs <folder with the phone helpers pd.mjs and own2.mjs>
// "Hizou test" has to be allowed to see files first. Nothing here needs a picture of the screen: Android says itself
// whether the window is kept out of them.
import { pathToFileURL } from 'node:url';
import { join } from 'node:path';
const at = (f) => import(pathToFileURL(join(process.argv[2], f)));
const { ready, open, look, ok, end, T, PW, sleep, adb, stop } = await at('own2.mjs');
const { home, start, page } = await at('pd.mjs');
const D = T + '/Round A', S = D + '/Sketchbook', NEW = ['just made 1.png', 'just made 2.png', 'just made 3.png'];
/** In, the way somebody comes in: the page knows of nothing before that. */
const into = async () => { const p = await page(); await p.until(`document.querySelector('.ph')`); await sleep(1500);
  if (await p.invoke('gate_shut')) { await p.until(`document.querySelector('input[type=password]')`); await p.fill('input[type=password]', PW); await p.run(`document.querySelector('input[type=password]').form?.requestSubmit() ?? document.querySelector('input[type=password]').closest('div').querySelector('button')?.click()`); }
  await p.until(`document.querySelector('.ph button[aria-label="Settings"]') && !document.querySelector('input[type=password]')`); await sleep(2500); await p.close(); return open(); };
await ready(); console.log('the phone is ready');
stop(); await sleep(900); start();
let p = await into();
if (!(await p.invoke('phone_own')).folders.some((f) => f.path === D)) await p.invoke('phone_add', { paths: [D] });
await look(p);
const has = async (n) => (await p.invoke('library')).rows.some((r) => r[5] === n && !r[11]);
const soon = async (f, ms) => { for (const s = Date.now(); Date.now() - s < ms; await sleep(200)) if (await f()) return Date.now() - s; return -1; };
const make = (n) => { adb('shell', `cp "${S}/Teacup.png" "${S}/.${n}" && mv "${S}/.${n}" "${S}/${n}"`); adb('shell', `am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d "file://${S}/${n.replaceAll(' ', '%20')}"`); };
const tidy = async () => { for (const n of NEW) adb('shell', `rm -f "${S}/${n}"`); };
await tidy(); await sleep(3000); await look(p);

// While Hizou is open
await p.run(`const was=window.hizouNew; window.__told=0; window.hizouNew=()=>{window.__told++;was()}`);
make(NEW[0]); let ms = await soon(() => has(NEW[0]), 15000); ok('a new picture shows while Hizou is open', ms >= 0, ms); console.log('     ', ms, 'ms, told', await p.run('return window.__told'), 'times');
// Away for a moment, twice within a minute
for (const n of NEW.slice(1)) { home(); await sleep(1500); make(n); await sleep(1000); start(); ms = await soon(() => has(n).catch(() => false), 12000); ok('one made while away shows on coming back, within the minute', ms >= 0, ms); console.log('     ', ms, 'ms'); }

// Screenshots. SECURE: Android keeps the window out of them.
const black = () => { const w = adb('shell', 'dumpsys window windows').split(/Window #\d+ /).find((x) => /app\.hizou\.library\.test\/app\.hizou\.library\.MainActivity/.test(x.split('\n')[0])) ?? ''; const f = /\bfl=([^\n]*)/.exec(w)?.[1] ?? ''; return /\bSECURE\b/.test(f) || !!(parseInt(f, 16) & 0x2000); }; // (as words, or as a number)
const is = (want) => soon(async () => black() === want, 6000).then((n) => n >= 0);
const had = (await p.invoke('library')).hasPin;
if (had) { console.log('there is a PIN already, from an earlier test'); process.exit(2); }
const again = async () => { p.close(); stop(); await sleep(900); start(); p = await into(); };
await p.invoke('phone_shots', { on: false }); ok('not allowed: black', await is(true));
// (The test version can be photographed until somebody chooses, also right after a start. The real one can't.)
await again();
await p.invoke('phone_shade', { clear: true }); await sleep(500); ok('the page alone can\'t change that', black());
await p.invoke('phone_shots', { on: true }); await again(); ok('allowed, nothing hidden: it shows', await is(false));
await p.run(`const i=document.createElement('input'); i.type='password'; i.id='made-up'; document.body.append(i)`); ok('black where a password is typed', await is(true));
await p.run(`document.getElementById('made-up').remove()`); ok('and not after it', await is(false));
if (await p.invoke('library').then((l) => l.hasGate)) { await p.invoke('gate_close'); ok('black at the gates', await is(true)); await again(); await is(false); }
await p.run('location.reload()').catch(() => {}); ok('black while the page is loaded again', await soon(async () => black(), 4000) >= 0); p.close(); p = await into(); ok('and it shows after that', await is(false));
await p.invoke('set_pin', { old: '', new: '2468' }); ok('a new PIN, and hidden folders show: black at once', black());
await again(); ok('locked after a start: it shows', (await p.invoke('library')).locked && (await is(false)));
await p.invoke('unlock', { pin: '2468' }); ok('black as soon as the PIN is in', black());
await p.invoke('phone_shade', { clear: true }); await sleep(500); ok('also if the page says otherwise', black());
await p.invoke('set_pin', { old: '2468', new: '' });
await p.invoke('phone_shots', { on: null }); await tidy(); await look(p); await again(); ok('as it was', !(await p.invoke('library')).hasPin && !(await has(NEW[0])));
console.log(p.errors.filter((e) => !/Failed to load/.test(e)).slice(0, 5)); p.close(); end();
