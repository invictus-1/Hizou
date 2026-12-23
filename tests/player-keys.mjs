// The names the player has for the keys the page passes on: node --experimental-strip-types tests/player-keys.mjs
import { readFileSync } from 'node:fs';
import assert from 'node:assert';
const src = readFileSync(new URL('../src/Tabs.tsx', import.meta.url), 'utf8'), from = src.indexOf('const NAMES'), to = src.indexOf('/** The tab that was closed last');
const { playerKey } = await import('data:text/javascript,' + encodeURIComponent((await import('typescript')).default.transpile(src.slice(from, to), { target: 99, module: 99 })));
const k = (key, ...m) => playerKey({ key, ctrlKey: m.includes('c'), altKey: m.includes('a'), shiftKey: m.includes('s') });
const want = { 'Ctrl+TAB': k('Tab', 'c'), 'Ctrl+Shift+TAB': k('Tab', 'c', 's'), 'Alt+Shift+LEFT': k('ArrowLeft', 'a', 's'), 'Ctrl+T': k('T', 'c', 's'), 'Ctrl+w': k('w', 'c'), 'Ctrl+3': k('3', 'c'), SPACE: k(' '), ESC: k('Escape'), O: k('O', 's'), PGDWN: k('PageDown'), ENTER: k('Enter'), 'Ctrl+F4': k('F4', 'c'), 'Shift+RIGHT': k('ArrowRight', 's') };
for (const [a, b] of Object.entries(want)) assert.equal(b, a);
assert.equal(k('Control', 'c'), null);
console.log(`ok   ${Object.keys(want).length} keys have the player's names, Ctrl alone has none`);
// Every key the player listens to has a name that can come out of this.
const lua = readFileSync(new URL('../src-tauri/player/player.lua', import.meta.url), 'utf8');
for (const key of ['Ctrl+TAB', 'Ctrl+Shift+TAB', 'Alt+Shift+LEFT', 'Ctrl+T', 'Ctrl+w', 'SPACE', 'ESC', 'PGDWN', 'ENTER', 'Shift+RIGHT']) assert.ok(lua.includes(`'${key}'`), key);
console.log('ok   the player listens to those names');
console.log('all good');
