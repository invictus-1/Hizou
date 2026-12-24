import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import assert from 'node:assert/strict';
import ts from 'typescript';

function read(name, model) {
  const input = readFileSync(new URL('../src/' + name + '.ts', import.meta.url), 'utf8');
  const js = ts.transpile(input.replaceAll('import.meta.env.', '({}).'), { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 });
  const exports = {};
  runInNewContext(js, { exports, navigator: { languages: ['en'] }, require: id => id === './model' ? model : id === './words' ? words : id === './lang/en.json' ? { __esModule: true, default: en } : {} });
  return exports;
}
const en = JSON.parse(readFileSync(new URL('../src/lang/en.json', import.meta.url), 'utf8')), words = read('words');
const { vaultNews, vaultStuck } = read('vaultText', read('model'));
const empty = { done: 0, bytes: 0, failed: 0, full: true, stopped: false };
for (const what of ['in', 'out', 'copy', 'back', 'export', 'encrypt', 'backup']) {
  const message = vaultNews({ what, sum: empty });
  assert.match(message, /no more room/i);
  assert.doesNotMatch(message, /encrypted already|up to date/i);
  assert.match(vaultNews({ what, sum: { ...empty, done: 2, bytes: 42 } }), /2 .*no more room/i);
}
console.log('ok   7 empty and 7 partial full-drive summaries');
assert.match(vaultNews({ what: 'encrypt', sum: { ...empty, full: false } }), /encrypted already/);
assert.match(vaultNews({ what: 'backup', sum: { ...empty, full: false } }), /up to date/);
console.log('ok   2 normal summaries');
// A practice of the rescue: stopped, it never says that it worked.
const tried = (more) => vaultNews({ what: 'practise', sum: { ...empty, full: false, ...more } });
assert.match(tried({ done: 3 }), /worked.*all 3 files/); assert.match(tried({ done: 3, others: 2 }), /2 files of your vault aren't/);
assert.doesNotMatch(tried({ stopped: true }), /worked/);
console.log('ok   a stopped practice never says that it worked');
// Taken out into a folder somebody picked: the message says which.
assert.match(vaultNews({ what: 'out', sum: { ...empty, full: false, done: 1, into: 'D:\\Pictures\\Sea' } }), /into D:\\Pictures\\Sea\./);
assert.doesNotMatch(vaultNews({ what: 'out', sum: { ...empty, full: false, done: 1, into: null } }), /into/);
console.log('ok   taken out says which folder');
assert.match(vaultStuck({ unread: true, here: false, path: 'Sample' }).more, /private files and folder names/);
console.log('ok   the missing-drive warning');
