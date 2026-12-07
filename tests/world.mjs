// Installs "Hizou Setup.exe" into a throwaway folder with its window showing, and checks that a new
// Hizou starts in the world its installer had: node tests/world.mjs <new work folder>
import assert from 'node:assert/strict';
import { mkdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { launch, sleep } from './drive.mjs';
const work = resolve(process.argv[2]), dir = join(work, 'app'), port = 9334;
mkdirSync(dir, { recursive: true });
const s = await launch(join(work, 'none'), { exe: 'Hizou Setup.exe', port, env: { HIZOU_TEST_INSTALL: dir, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}` } });
await s.until(`document.querySelector('#s-welcome.on')`); await sleep(1200);
await s.shot(join(work, 'setup.png'));
await s.run(`document.getElementById('btnInstall').click()`);
await s.until(`document.querySelector('#s-done.on')`, 60000); await sleep(800);
await s.shot(join(work, 'done.png'));
const shown = await s.run(`return document.documentElement.dataset.theme`);
assert.deepEqual(s.errors, []);
await s.close();
assert.equal(readFileSync(join(dir, 'world.txt'), 'utf8'), shown); console.log('ok  installed in', shown);
for (const when of ['first', 'second']) {
  const h = await launch(join(work, 'lib'), { exe: join(dir, 'Hizou.exe') });
  await h.until(`document.querySelector('.hz-welcome')`);
  assert.equal(await h.run(`return document.documentElement.dataset.theme`), shown); console.log(`ok  ${when} start in the same world`);
  assert.deepEqual(h.errors, []);
  await h.close();
}
process.exit(0);
