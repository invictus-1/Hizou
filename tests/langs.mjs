// Hizou in every language, and with texts 40 % longer: node tests/langs.mjs <demo library> <work folder> [folder for pictures] [hizou.exe]
// Nothing may be cut off, pushed into a second line or over something else, and no text may still be English.
import { mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { launch, soon } from './drive.mjs';
import { PLAIN, TIGHT } from './tight.mjs';

const [lib, work, pictures, exe = 'src-tauri/target/release/hizou.exe'] = process.argv.slice(2), data = join(work, 'langs-data');
mkdirSync(data, { recursive: true });
const table = (l) => JSON.parse(readFileSync(new URL(`../src/lang/${l}.json`, import.meta.url), 'utf8'));
const TAGS = { de: 'de-AT', es: 'es-419', ru: 'ru-RU', zh: 'zh-TW', ja: 'ja-JP', ko: 'ko-KR' };
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${ok ? '' : extra}`); if (!ok) fails++; };

/** Each page of the window, and the tools that open over it. */
const PAGES = ['videos', 'continue', 'images', 'folders', 'tags', 'duplicates', 'bin', 'stats', 'settings'];
const open = async (h, t) => { await h.reload(`localStorage.setItem('hizou.view', '{"t":"${t}"}'); localStorage.setItem('hizou.home', 'false')`); await h.until(`document.querySelector('.hz-app .hz-main')`); await h.run(`document.querySelector('.hz-side .hz-nav:nth-child(2)') && 0`); await h.calm(); };

/** The same in the smallest window there is (tauri.conf.json). */
const small = async (h, name) => {
  await h.send('Emulation.setDeviceMetricsOverride', { width: 760, height: 480, deviceScaleFactor: 0, mobile: false }); await h.calm();
  const tight = await h.run(TIGHT); check(`${name} fits the smallest window`, !tight.length, tight.join('\n       '));
  if (tight.length) await h.shot(join(work, `small ${name.replace(':', '')}.png`));
  await h.send('Emulation.clearDeviceMetricsOverride'); await h.calm();
};

/** The page gets these texts from now on, whatever Hizou has. */
const instead = (h, words) => h.send('Page.enable').then(() => h.send('Page.addScriptToEvaluateOnNewDocument', { source: `(() => { const real = window.fetch, said = ${JSON.stringify(JSON.stringify({ lang: 'de', words, chosen: null }))};
  window.fetch = (u, o) => String(u) === 'http://ipc.localhost/words' ? Promise.resolve(new Response(said, { headers: { 'Content-Type': 'application/json', 'Tauri-Response': 'ok' } })) : real.call(window, u, o); })()` }));

let h = await launch(data, { exe, env: { HIZOU_LANG: 'en' } });
await h.until(`document.querySelector('.hz-welcome')`); await h.calm();
await h.invoke('add_root', { path: lib.replaceAll('/', '\\') });
await h.remap(); await h.until(`document.querySelectorAll('.hz-card').length >= 5`);
await h.until(`!document.querySelector('.hz-job') && document.querySelectorAll('.hz-card img').length >= 5`, 240000);
for (const p of PAGES) { await open(h, p); await small(h, `en: ${p}`); }
check('English is English', await h.run(`return document.documentElement.lang === 'en' && document.querySelector('.hz-foot').textContent.includes('Settings')`));
await h.close();

for (const [l, tag] of Object.entries(TAGS)) {
  const w = table(l);
  h = await launch(data, { exe, env: { HIZOU_LANG: tag } });
  await h.until(`document.querySelector('.hz-app, .hz-hm')`, 60000); await h.calm();
  check(`${l}: found for ${tag}`, (await h.run(`return document.documentElement.lang`)) === l);
  for (const p of PAGES) {
    await open(h, p);
    const tight = await h.run(TIGHT);
    check(`${l}: ${p} fits`, !tight.length, tight.join('\n       '));
    if (pictures) { mkdirSync(pictures, { recursive: true }); await h.shot(join(pictures, `Hizou ${l} ${p}.png`)); }
    await small(h, `${l}: ${p}`);
  }
  check(`${l}: the settings say so`, await h.run(`return document.body.textContent.includes(${JSON.stringify(w['Same as Windows'])}) && document.querySelector('.hz-foot').textContent.includes(${JSON.stringify(w.Settings)})`));
  await h.run(`document.querySelector('.hz-home').click()`); await h.until(`document.querySelector('.hm-doors')`); await h.calm();
  const tight = await h.run(TIGHT); check(`${l}: the start page fits`, !tight.length, tight.join('\n       '));
  if (pictures) await h.shot(join(pictures, `Hizou ${l} home.png`));
  await small(h, `${l}: the start page`);
  check(`${l}: no error on the page`, !h.errors.length, h.errors.join('\n'));
  await h.close();
}

// Chosen in the settings: at once, still there the next time, and back to Windows'.
const pick = (v) => `const s = [...document.querySelectorAll('.hz-pick select')].find((s) => [...s.options].some((o) => o.value === 'system')); window.before = 1; Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(s, '${v}'); s.dispatchEvent(new Event('change', { bubbles: true }))`;
const speaks = (l) => soon(() => h.run(`return !window.before && document.documentElement.lang === '${l}' && !!document.querySelector('.hz-app')`).catch(() => false));
h = await launch(data, { exe, env: { HIZOU_LANG: 'pt-BR' } });
check('Portuguese is English', await speaks('en'));
await open(h, 'settings'); await h.run(pick('ja')); check('a choice counts at once', await speaks('ja'));
await h.close(); h = await launch(data, { exe, env: { HIZOU_LANG: 'pt-BR' } });
check('and the next time', await speaks('ja'));
await open(h, 'settings'); await h.run(pick('system')); check('back to the language of Windows', await speaks('en'));

// Every text longer, and marked: what has no mark was never translated.
const longer = (s) => { const n = Math.max(1, Math.round(s.length * 0.4)); return `${s}${s.length > 12 ? ' ' : ''}${'wxyz '.repeat(n).slice(0, n).trim() || 'w'}¦`; };
const long = Object.fromEntries(Object.entries(table('de')).map(([k, v]) => { const en = k.split('||')[0]; return [k, Array.isArray(v) ? [longer(en), longer(en)] : longer(en)]; }));
await instead(h, long);
for (const p of PAGES) {
  await open(h, p);
  const tight = await h.run(TIGHT);
  check(`40 % longer: ${p} fits`, !tight.length, tight.join('\n       '));
  const plain = await h.run(PLAIN);
  check(`every text of ${p} can be translated`, !plain.length, plain.slice(0, 20).join('\n       '));
  if (pictures) await h.shot(join(work, `long ${p}.png`));
}
await h.close();
console.log(fails ? `${fails} FAILED` : 'all good');
process.exit(fails ? 1 : 0);
