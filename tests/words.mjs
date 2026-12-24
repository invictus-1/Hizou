// Every text a person reads, in every language Hizou speaks: node tests/words.mjs (tests/page.mjs runs it too).
//
// It finds the texts in the page, the setup, Rust and Android, and holds src/lang/*.json against them. `node tests/words.mjs list`
// writes src/lang/list.json again, for translators: where a text is, its hint, and its two English forms if it's counted.
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import ts from 'typescript';

const root = new URL('../', import.meta.url), read = (p) => readFileSync(new URL(p, root), 'utf8').replaceAll('\r\n', '\n');
export const LANGS = { de: 2, es: 2, ru: 3, zh: 1, ja: 1, ko: 1 };
const files = (dir, kinds) => readdirSync(new URL(dir + '/', root), { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? (['node_modules', 'dist', 'target', 'gen', 'generated', 'lang', 'fonts'].includes(e.name) ? [] : files(`${dir}/${e.name}`, kinds)) : kinds.some((k) => e.name.endsWith(k)) ? [`${dir}/${e.name}`] : [])).sort();
const K = ts.SyntaxKind;

/* ---------- the page ---------- */

const CALLS = { tr: false, trx: false, key: false, answered: false, trn: true, counted: true };
/** What isn't words: names, a program's command, keys. */
const NOT = /^(Hizou( 秘蔵| \{\}\.?)?|Del|Stash|OK|Meta|Dead|Process|Unidentified|winget install Gyan\.FFmpeg|DM?CIM|Enter|Escape|Tab|Arrow\w+|Delete|Backspace|Home|End|Page(Up|Down)|Shift|Control|Alt|Space|V \/ B|[A-Z]|Could not encode the image\.|PNG|JPG|WEBP|fps|px)$/;
const reads = (s) => /[A-Za-z]{2}/.test(s) && !NOT.test(s.trim());
const sentence = (s) => (/^[A-Z][a-z']+( |$|…|\.|,|:)/.test(s) || /^[A-Z] [a-z]/.test(s) || /[a-z] [a-z]+ [a-z]/.test(s)) && !/px\b|<svg|<defs|<g |<path|<rect|<circle|clamp\(|\[data-|^\w+ [\w-]+=|(^| )(hz|st|ph|hm|gz|w|wl)-/.test(s);
/** The texts of a page's file, and those that nobody marked. */
export function page(path, code = read(path)) {
  const sf = ts.createSourceFile(path, code, ts.ScriptTarget.Latest, true, path.endsWith('x') ? ts.ScriptKind.TSX : ts.ScriptKind.TS), used = [], left = [];
  const at = (n) => `${path}:${sf.getLineAndCharacterOfPosition(n.getStart()).line + 1}`;
  const visit = (n) => {
    if (ts.isImportDeclaration(n) || ts.isTypeNode(n)) return;
    if (ts.isCallExpression(n) && ts.isIdentifier(n.expression) && n.expression.text in CALLS) {
      const name = n.expression.text, text = n.arguments[name === 'answered' ? 1 : 0];
      // One that is worked out was marked where it stands.
      if (text && ts.isStringLiteralLike(text)) used.push({ text: text.text, counted: CALLS[name], at: at(n) });
      else if (text && ts.isTemplateExpression(text)) left.push([at(n), text.getText()]);
      n.arguments.forEach((a) => { if (a !== text || !ts.isStringLiteralLike(a)) visit(a); });
      return;
    }
    if (ts.isCallExpression(n) && /^(keys|invoke|listen|many|matchMedia)$/.test(n.expression.getText())) { n.arguments.forEach((a) => { if (!ts.isStringLiteralLike(a)) visit(a); }); return; }
    if (ts.isJsxText(n) && reads(n.text)) left.push([at(n), n.text.trim()]);
    if (ts.isJsxAttribute(n) && n.initializer && ts.isStringLiteral(n.initializer)) { if (/^(title|aria-label|label|placeholder|alt)$/.test(n.name.getText()) && reads(n.initializer.text)) left.push([at(n), n.initializer.text]); return; }
    const words = ts.isStringLiteralLike(n) ? n.text : ts.isTemplateExpression(n) ? [n.head.text, ...n.templateSpans.map((s) => s.literal.text)].join('{}') : '';
    if (words && reads(words) && sentence(words)) {
      const p = n.parent, compared = ts.isBinaryExpression(p) && [K.EqualsEqualsEqualsToken, K.ExclamationEqualsEqualsToken].includes(p.operatorToken.kind);
      if (!compared && !ts.isCaseClause(p) && !(ts.isPropertyAssignment(p) && p.name === n)) left.push([at(n), words]);
    }
    ts.forEachChild(n, visit);
  };
  visit(sf);
  return { used, left };
}

/* ---------- Rust ---------- */

/** All quoted texts of Rust code, without comments and tests: [text, line, what stands before it]. */
export function quoted(code) {
  const out = [], end = code.search(/#\[cfg\(test\)\]\n(#\[path[^\n]*\n)?(pub(\(\w+\))? )?mod \w+/);
  if (end >= 0) code = code.slice(0, end);
  let i = 0, line = 1;
  const next = (n = 1) => { while (n--) { if (code[i] === '\n') line++; i++; } };
  while (i < code.length) {
    const c = code[i], raw = /^b?r(#*)"/.exec(code.slice(i, i + 8));
    if (c === '/' && code[i + 1] === '/') while (i < code.length && code[i] !== '\n') next();
    else if (c === '/' && code[i + 1] === '*') { while (i < code.length && !(code[i] === '*' && code[i + 1] === '/')) next(); next(2); }
    else if (raw && !/[\w]/.test(code[i - 1] ?? ' ')) { const stop = code.indexOf('"' + raw[1], i + raw[0].length); next(stop + 1 + raw[1].length - i); }
    else if (c === "'") { const m = /^'(\\u\{\w+\}|\\x\w\w|\\.|[^\\'])'/su.exec(code.slice(i, i + 14)); next(m ? m[0].length : 1); }
    else if (c === '"') {
      const from = i, at = line; let s = ''; next();
      while (i < code.length && code[i] !== '"') {
        if (code[i] !== '\\') { s += code[i]; next(); continue; }
        next();
        if (code[i] === '\n') { while (/\s/.test(code[i])) next(); continue; }
        if (code[i] === 'u') { const m = /^u\{(\w+)\}/.exec(code.slice(i)); s += String.fromCodePoint(parseInt(m[1], 16)); next(m[0].length); continue; }
        s += { n: '\n', t: '\t', r: '\r', 0: '\0' }[code[i]] ?? code[i]; next();
      }
      next(); out.push([s, at, code.slice(Math.max(0, from - 60), from)]);
    } else next();
  }
  return out;
}
/** `{}` has no name in Rust. Here the first is {1}. */
export const named = (s) => { let n = 0; return s.replace(/\{\{|\}\}|\{([a-z_]*)(:[^}]*)?\}/gi, (all, name) => (all === '{{' ? '{' : all === '}}' ? '}' : `{${name || ++n}}`)); };

/** Rust answers in English and the page translates it (said() in src/words.ts). So every sentence there is one of the texts, but
    for what only a developer sees, what is written into a file, and Hizou Rescue, which is a program for the command line. */
const DEVELOPER = /^(Not something the player does|This folder holds (files|photos)|error while|\[hizou\]|libmpv is|could not load|main window config|mpv_create|not a |no (window|first|picture)|these tests|before the|the (file is|power)|this (picture|file|encrypted)|a short|not ours)|^\{(n|name|n\}: |name\}: )?[^}]*\}: \{|^\{what\} \{1\}: \{e\}$|^\{n\} \{what\}$|^\{1\} \{2\}$|\.(jpg|exe)$|\{(end|ext)\}$|^\{FILES\}|^vault\.key old|^ (and|order|from) |\?\d|_id\b|\bselect [^.]* from\b|\b[a-z]\.(path|id|name|private|guard|missing|blob|videos)\b/;
const CONST = { NO_WRITE: "Couldn't write", KEY_FILE: 'vault.key', CHANGED: 'changed just now, so it was kept.' };
/** What a longer job is called. It's given to one of these. */
const JOB = /(\bprogress|\(go\.say\)|\bsay|\bstep|\bline|label: |"what": |unwrap_or_else\(\|\|)\s*\(?\s*$|\bstep\(if \w+ \{ $|\{ "Encrypting" \} else \{ $/;
export function rust(path, code = read(path)) {
  const used = [];
  for (const [raw, line, before] of quoted(code)) {
    const text = named(raw).replace(/\{([A-Z_]+)\}/g, (all, n) => CONST[n] ?? all).trim(), at = `${path}:${line}`, call = /\b(tr|fill|key|count)\(\s*$/.exec(before);
    if (call) { used.push({ text: named(raw), counted: call[1] === 'count', at }); continue; }
    if (/((assert\w*!|\bexpect|contains|starts_with|panic!|println!)\s*\([^;{}]*|InvalidInput, |InvalidData, )$/.test(before) || DEVELOPER.test(text)) continue;
    if (JOB.test(before) && /^[A-Z][a-z]/.test(text)) used.push({ text, at });
    else if ((/^[A-Z{]/.test(text) || /^[\w.-]+\.(dll|lua) is/.test(text)) && /[a-z}:] [a-zA-Z'"(]/.test(text) && (/[\w)}”"][.?!]$|\*$/.test(text) || /: \{\w+\}$/.test(text) || /format!\(\s*$/.test(before) || /const \w+: &str = $/.test(before))) used.push({ text, at });
  }
  return used;
}
/** The setup's Rust shows its texts itself, so each is marked: err() translates what it's given. */
function setup(path) {
  return quoted(read(path)).filter(([text, , before]) => /\b(tr|fill|key|err)\(\s*$/.test(before) || /Mode::\w+ => $/.test(before) && / /.test(text)).map(([text, line]) => ({ text, at: `${path}:${line}` }));
}
const ANDROID = 'android/app/src/main/res/values/words.xml';
const android = (at = ANDROID) => [...read(at).matchAll(/<string name="(\w+)">([^<]*)</g)].map((m) => [m[1], m[2].replaceAll("\\'", "'")]);
/** Android's own files, from the same texts. */
export const phoneFile = (words) => `<?xml version="1.0" encoding="utf-8"?>\n<!-- From src/lang: node tests/words.mjs android -->\n<resources>\n${android().map(([name, text]) => `    <string name="${name}">${(words[text] ?? text).replaceAll("'", "\\'").replaceAll('&', '&amp;')}</string>\n`).join('')}</resources>\n`;
/** The list of what can go wrong (problem_list.rs). The page shows those as they come. */
const problems = (path) => { const code = read(path), from = code.indexOf('problems! {'); return quoted(code.slice(from)).map(([text, line]) => ({ text, at: `${path}:${line + code.slice(0, from).split('\n').length - 1}` })); };

/* ---------- all of them ---------- */

/** Every text and where it's used, and what nobody marked. */
export function everything() {
  const all = new Map(), left = [];
  const add = (list) => list.forEach(({ text, counted, at }) => { const u = all.get(text) ?? { counted: false, at: [] }; u.counted ||= !!counted; u.at.push(at); all.set(text, u); });
  for (const f of files('src', ['.ts', '.tsx']).filter((f) => !/\/(words|locks|motion)\.ts$/.test(f))) { const p = page(f); add(p.used); left.push(...p.left); }
  for (const f of files('src-tauri/src', ['.rs']).filter((f) => !/_test\.rs$|\/problem\w*\.rs$|\/bin\//.test(f))) add(rust(f));
  add(problems('src-tauri/src/problem_list.rs'));
  for (const f of files('installer/src-tauri/src', ['.rs'])) add(setup(f));
  for (const [text, at] of read('src-tauri/player/player.lua').split('\n').flatMap((l, i) => [...l.matchAll(/\btr\('([^']+)'/g)].map((m) => [m[1], `src-tauri/player/player.lua:${i + 1}`]))) add([{ text, at }]);
  const app = page('installer/ui/app.js'); add(app.used); left.push(...app.left.filter(([, t]) => !/^(Hizou|[a-z-]+)$/.test(t)));
  const html = read('installer/ui/index.html');
  add([...html.matchAll(/ data-t>([^<]+)<|aria-label="([^"]+)"/g)].map((m) => ({ text: m[1] ?? m[2], at: 'installer/ui/index.html' })));
  left.push(...[...html.replace(/<(title|script|style)[^>]*>[^<]*<\/\1>/g, '').matchAll(/<(\w+)([^<>]*)>([^<]*[A-Za-z]{2}[^<]*)</g)].filter((m) => !/ data-t$| id="barTitle"$/.test(m[2])).map((m) => ['installer/ui/index.html', m[3]]));
  add(android().map(([, text]) => ({ text, at: ANDROID })));
  return { all, left };
}
const table = (name) => JSON.parse(read(`src/lang/${name}.json`));
const places = (s) => [...new Set([...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]))].sort();
/** What is wrong in one language's file. */
export function faults(name, forms, words, all) {
  const wrong = [], keys = Object.keys(words);
  keys.forEach((k, i) => { if (i && keys[i - 1] >= k) wrong.push(`${name}: not sorted at ${k}`); });
  for (const [k, v] of Object.entries(words)) {
    const u = all.get(k), say = (what) => wrong.push(`${name}: ${JSON.stringify(k)} ${what}`);
    if (!u) { say("isn't used anywhere"); continue; }
    if (u.counted ? !Array.isArray(v) || v.length !== forms : typeof v !== 'string') { say(u.counted ? `needs ${forms} forms` : 'needs one text'); continue; }
    for (const s of [v].flat()) {
      const want = places(k), has = places(s);
      // "One page" may leave out the number.
      if (u.counted && want.includes('n') && !has.includes('n')) has.push('n');
      if (want.join() !== has.sort().join()) say(`has other places in ${JSON.stringify(s)}`);
      if (!s.trim() || s.includes('||') || s !== s.trim()) say('is empty, has the hint in it, or a space at its end');
      if (/ (kein|nicht) \1 /.test(s)) say('says a word twice');
    }
  }
  return wrong;
}

// For translators: puts the parts of one language together, and says what's wrong or missing. node tests/words.mjs join de <folder>
if (process.argv[2] === 'join') {
  const [, , , l, dir] = process.argv, { all } = everything(), got = Object.assign({}, ...readdirSync(dir).filter((f) => f.startsWith(l + '-') && f.endsWith('.json')).sort().map((f) => JSON.parse(readFileSync(`${dir}/${f}`, 'utf8'))));
  const out = Object.fromEntries(Object.keys(got).sort().map((k) => [k, got[k]])), wrong = faults(l, LANGS[l], out, all), missing = [...all.keys()].filter((k) => !(k in out)).sort();
  writeFileSync(new URL(`src/lang/${l}.json`, root), JSON.stringify(out, null, 1) + '\n');
  console.log([...wrong, ...missing.map((k) => `missing: ${JSON.stringify(k)}`)].slice(0, 80).join('\n') || `${l}: all ${Object.keys(out).length} texts, nothing wrong`);
}
if (process.argv[2] === 'android') for (const l of Object.keys(LANGS)) {
  mkdirSync(new URL(`android/app/src/main/res/values-${l}/`, root), { recursive: true });
  writeFileSync(new URL(ANDROID.replace('values', `values-${l}`), root), phoneFile(table(l)));
}
if (process.argv[2] === 'list') {
  const { all, left } = everything(), en = table('en'), out = {};
  for (const k of [...all.keys()].sort()) out[k] = { at: all.get(k).at, ...(k.includes('||') && { hint: k.split('||')[1] }), ...(all.get(k).counted && { forms: en[k] ?? null }) };
  writeFileSync(new URL('src/lang/list.json', root), JSON.stringify(out, null, 1) + '\n');
  console.log(`${all.size} texts, ${[...all.values()].filter((u) => u.counted).length} of them counted`);
  if (left.length) console.log(left.map((l) => l.join('  ')).join('\n'));
}

/** The test itself. A language has every text there is, or it isn't offered. */
export async function check(test) {
  const { all, left } = everything();
  test('every text a person reads is marked for translating', left.length === 0, left.map((l) => l.join('  ')).join('\n'));
  // A finder that finds too little would let everything pass.
  test('the finder finds them', all.size > 1600 && ['Recently played', "Couldn't write {1}: {e}", 'Autoplay off', 'Install Hizou', 'Hizou is at work', "Couldn't start Hizou"].every((k) => all.has(k)), `${all.size}`);
  const en = table('en'), counted = [...all].filter(([, u]) => u.counted).map(([k]) => k);
  test('English has both forms of what is counted, and nothing else', counted.every((k) => en[k]?.length === 2) && Object.keys(en).every((k) => all.get(k)?.counted), [...counted.filter((k) => en[k]?.length !== 2), ...Object.keys(en).filter((k) => !all.get(k)?.counted)].join('\n'));
  for (const [l, forms] of Object.entries(LANGS)) {
    const words = table(l), wrong = [...faults(l, forms, words, all), ...[...all.keys()].filter((k) => !(k in words)).map((k) => `${l} misses ${JSON.stringify(k)}`)];
    test(`${l} has every text, with its places and forms`, wrong.length === 0, wrong.slice(0, 30).join('\n'));
    test(`Android's file in ${l} is the same`, read(ANDROID.replace('values', `values-${l}`)) === phoneFile(words), 'node tests/words.mjs android');
  }
  // What the page makes of them, with its own code.
  const js = ts.transpileModule(read('src/words.ts').replace("import en from './lang/en.json';", `const en = ${JSON.stringify(en)};`).replace(/import \{ invoke \}[^\n]*/, 'const invoke = async () => ({});'), { compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 } }).outputText;
  const w = await import('data:text/javascript;base64,' + Buffer.from(js).toString('base64')), is = (name, a, b) => test(name, a === b, `${a}\n   instead of ${b}`);
  is('English counts', [1, 2, 0].map((n) => w.trn('{n} files', n)).join(), '1 file,2 files,0 files');
  is('English stays as Hizou said it', w.said("Couldn't write a: b"), "Couldn't write a: b");
  w.speak('ru', table('ru'));
  is('Russian has three forms', [1, 2, 5, 11, 21, 112].map((n) => w.trn('{n} files', n).replace(/\d+/, '').trim()).join(), 'файл,файла,файлов,файлов,файл,файлов');
  const ru = table('ru'), hidden = Object.keys(ru).filter((k) => Array.isArray(ru[k]) && !k.includes('{n}') && !k.endsWith('||under a big number'));
  test('Russian calls 21 things "they" where no number is shown', hidden.length >= 9 && hidden.every((k) => [1, 2, 5, 21].every((n) => w.trn(k, n) === ru[k][n === 1 ? 0 : 2])), hidden.join('\n   '));
  is('and still counts under a big number', [1, 2, 5, 21].map((n) => w.trn('images||under a big number', n)).join(), 'изображение,изображения,изображений,изображение');
  w.speak('de', table('de'));
  const de = table('de'), into = (k, v) => de[k].replace(/\{(\w+)\}/g, (_, n) => v[n]);
  is('an answer with a path is said in German', w.said("Couldn't write D:\\a {1}: b.mp4: denied"), into("Couldn't write {1}: {e}", { 1: 'D:\\a {1}', e: 'b.mp4: denied' }));
  is('one with a number too', w.said('12 studios'), into('{n} studios', { n: '12' }));
  is('two sentences are said one after the other', w.said('Wrong PIN. The gates are shut.'), `${de['Wrong PIN.']} ${de['The gates are shut.']}`);
  is('what nobody translated stays', w.said('os error 5'), 'os error 5');
  is('a name with a place in it is not filled in again', w.tr('Close {name}', { name: '{name}' }), into('Close {name}', { name: '{name}' }));
  test('code still sees the English answer', w.answered('Error: still busy with it', 'still busy'), '');
}
