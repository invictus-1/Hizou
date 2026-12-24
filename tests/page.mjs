// The page's own small rules: node tests/page.mjs
import { readFileSync } from 'node:fs';
import assert from 'node:assert';
import ts from 'typescript';

const read = (path) => readFileSync(new URL('../' + path, import.meta.url), 'utf8');
const load = (code) => import('data:text/javascript,' + encodeURIComponent(ts.transpile(code, { target: 99, module: 99 })));

// A picture that moves isn't edited.
const { moves } = await load(read('src/edit/moving.ts'));
const b = (...parts) => Uint8Array.from(parts.flatMap((p) => (typeof p === 'string' ? [...p].map((c) => c.charCodeAt(0)) : p)));
const chunk = (name, n) => [0, 0, 0, n, ...b(name), ...Array(n + 4).fill(7)];
const png = (...c) => b([0x89], 'PNG\r\n\x1a\n', chunk('IHDR', 13), ...c);
const webp = (flags) => b('RIFF', [0, 0, 0, 0], 'WEBPVP8X', [10, 0, 0, 0, flags, 0, 0, 0]);
assert.ok(moves(png(chunk('acTL', 8), chunk('IDAT', 4))));
assert.ok(!moves(png(chunk('tEXt', 9), chunk('IDAT', 4), chunk('acTL', 8))));
assert.ok(moves(webp(0x12)) && !moves(webp(0x10)) && !moves(b('RIFF', [0, 0, 0, 0], 'WEBPVP8 ', Array(20).fill(255))));
assert.ok(moves(b([0, 0, 0, 24], 'ftypavis')) && !moves(b([0, 0, 0, 24], 'ftypavif')) && moves(b('GIF89a')));
assert.ok(!moves(b([255, 216, 255, 224], Array(40).fill(0))) && !moves(new Uint8Array(0)) && !moves(png([0, 0])));
assert.match(read('src/edit/Editor.tsx'), /edit_source[^\n]*\n\s*if \(moves\(/, 'the editor asks before it draws anything');

console.log('ok   a picture that moves is not edited');

// An older setup says so.
const app = read('installer/ui/app.js');
const { newer } = await load('export ' + app.match(/^const newer = .*$/m)[0]);
assert.ok(newer('1.8.0', '1.7.1') && newer('1.10.0', '1.9.9') && newer('2.0.0', '1.9.9'));
assert.ok(!newer('1.7.1', '1.7.1') && !newer('1.7.1', '1.8.0') && !newer('1.9.9', '1.10.0'));
console.log('ok   an older setup says so');
// Every text in every language.
const { check } = await import('./words.mjs');
await check((name, fine, why) => { assert.ok(fine, `${name}\n${why}`); console.log('ok   ' + name); });
console.log('all good');
