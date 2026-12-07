// Publishes a release, which is where Hizou looks for updates.
//   npm run release -- 0.3.0 "What changed" (or a file with the notes)
// Sets the version, builds and signs the setup, then commits, pushes and creates the GitHub release.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, sep } from 'node:path';

process.chdir(join(import.meta.dirname, '..'));
const [version, notes] = process.argv.slice(2);
const stop = (why) => { console.error(why); process.exit(1); };
const run = (cmd, ...args) => execFileSync(cmd, args, { stdio: 'inherit' });
const ask = (cmd, ...args) => execFileSync(cmd, args).toString().trim();
const key = join(homedir(), '.hizou-release', 'update.key');

if (!/^\d+\.\d+\.\d+$/.test(version ?? '') || !notes) stop('Usage: npm run release -- 0.3.0 "What changed"');
if (!existsSync(key)) stop(`The signing key is missing: ${key}`);
if (ask('git', 'status', '--porcelain')) stop('Commit your changes first.');
if (ask('git', 'branch', '--show-current') !== 'main') stop('Releases are made from main.');
if (ask('git', 'tag', '-l', `v${version}`)) stop(`v${version} already exists.`);

// The first version in each of these files is Hizou's own.
for (const f of ['package.json', 'src-tauri/tauri.conf.json', 'installer/src-tauri/tauri.conf.json']) writeFileSync(f, readFileSync(f, 'utf8').replace(/"version": "[^"]+"/, `"version": "${version}"`));
for (const f of ['src-tauri/Cargo.toml', 'installer/src-tauri/Cargo.toml']) writeFileSync(f, readFileSync(f, 'utf8').replace(/^version = "[^"]+"/m, `version = "${version}"`));
execFileSync('npm install --package-lock-only --ignore-scripts', { stdio: 'inherit', shell: true });
// Without this, the programs would carry this PC's user name in their build paths.
execFileSync('npm run setup', { stdio: 'inherit', shell: true, env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: `--remap-path-prefix=${homedir()}=.` } });
const plain = (s) => s.split(sep).join('/').replaceAll('//', '/').toLowerCase();
for (const f of ['hizou.exe', 'hizou-setup.exe']) {
  const text = plain(readFileSync(`src-tauri/target/release/${f}`, 'latin1'));
  if (text.includes(plain(homedir()))) stop(`${f} still contains ${homedir()}.`);
}

mkdirSync('release', { recursive: true });
const setup = `release/Hizou-Setup-${version}.exe`;
copyFileSync('Hizou Setup.exe', setup);
run(process.execPath, 'node_modules/@tauri-apps/cli/tauri.js', 'signer', 'sign', '-f', key, '-p', '', setup);

run('git', 'commit', '-am', `Hizou ${version}`);
run('git', 'tag', `v${version}`);
run('git', 'push', 'origin', 'main', `v${version}`);
// A draft first: it only goes public once what GitHub has is the same as what was built here.
const args = existsSync(notes) ? ['--notes-file', notes] : ['--notes', notes];
run('gh', 'release', 'create', `v${version}`, setup, `${setup}.sig`, '--draft', '--title', `Hizou ${version}`, ...args);
const sent = JSON.parse(ask('gh', 'release', 'view', `v${version}`, '--json', 'assets')).assets.find((a) => a.name === `Hizou-Setup-${version}.exe`);
if (sent?.digest !== 'sha256:' + createHash('sha256').update(readFileSync(setup)).digest('hex')) stop('GitHub has a different file. The release is still a draft.');
run('gh', 'release', 'edit', `v${version}`, '--draft=false', '--latest');
