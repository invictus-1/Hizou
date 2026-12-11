// Publishes a release, which is where Hizou looks for updates. In this order:
//   npm run release -- 0.3.0                   sets the version, builds and checks the setup, then commits
//   (the setup gets signed with Security\keys.ps1 in the suite folder, which asks for the key's password)
//   npm run release -- 0.3.0 "What changed"    (or a file with the notes) checks the signature, pushes and creates the GitHub release
import { execFileSync } from 'node:child_process';
import { createHash, createPublicKey, verify } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, sep } from 'node:path';

process.chdir(join(import.meta.dirname, '..'));
const [version, notes] = process.argv.slice(2);
const stop = (why) => { console.error(why); process.exit(1); };
const run = (cmd, ...args) => execFileSync(cmd, args, { stdio: 'inherit' });
const ask = (cmd, ...args) => execFileSync(cmd, args).toString().trim();
const name = `Hizou-Setup-${version}.exe`, setup = `release/${name}`;

if (!/^\d+\.\d+\.\d+$/.test(version ?? '')) stop('Usage: npm run release -- 0.3.0, and once the setup is signed: npm run release -- 0.3.0 "What changed"');
if (ask('git', 'status', '--porcelain')) stop('Commit your changes first.');
if (ask('git', 'branch', '--show-current') !== 'main') stop('Releases are made from main.');
if (ask('git', 'tag', '-l', `v${version}`)) stop(`v${version} already exists.`);

if (notes === undefined) build(); else publish();

function build() {
  // The first version in each of these files is Hizou's own.
  for (const f of ['package.json', 'src-tauri/tauri.conf.json', 'installer/src-tauri/tauri.conf.json']) writeFileSync(f, readFileSync(f, 'utf8').replace(/"version": "[^"]+"/, `"version": "${version}"`));
  for (const f of ['src-tauri/Cargo.toml', 'installer/src-tauri/Cargo.toml']) writeFileSync(f, readFileSync(f, 'utf8').replace(/^version = "[^"]+"/m, `version = "${version}"`));
  execFileSync('npm install --package-lock-only --ignore-scripts', { stdio: 'inherit', shell: true });
  // Without this, the programs would carry this PC's user name in their build paths.
  execFileSync('npm run setup', { stdio: 'inherit', shell: true, env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: `--remap-path-prefix=${homedir()}=.` } });
  const plain = (s) => s.split(sep).join('/').replaceAll('//', '/').toLowerCase();
  for (const f of ['hizou.exe', 'hizou-rescue.exe', 'hizou-setup.exe']) {
    const text = plain(readFileSync(`src-tauri/target/release/${f}`, 'latin1'));
    if (text.includes(plain(homedir()))) stop(`${f} still contains ${homedir()}.`);
  }
  mkdirSync('release', { recursive: true });
  copyFileSync('Hizou Setup.exe', setup);
  // Always a commit, even when the version was set already: publish() looks for it.
  run('git', 'commit', '-a', '--allow-empty', '-m', `Hizou ${version}`);
  console.log(`\nBuilt ${setup}. Test it. To get it signed, this line goes in Security\\to-sign.txt, and then Security\\keys.ps1 signs it:\n\n  hizou Hizou\\release\\${name}\n\nThen run this again with the notes.`);
}

function publish() {
  if (!notes.trim()) stop('The notes are empty.');
  if (ask('git', 'log', '-1', '--format=%s') !== `Hizou ${version}`) stop(`The last commit isn't "Hizou ${version}", so the setup isn't what main has now. Build it again, without the notes.`);
  if (!existsSync(setup)) stop(`${setup} is missing. Build it first, without the notes.`);
  if (!existsSync(`${setup}.sig`)) stop(`${setup} isn't signed yet.`);
  const data = readFileSync(setup);
  if (!signed(data, readFileSync(`${setup}.sig`, 'utf8'))) stop(`The signature doesn't match ${setup}, so installed copies wouldn't take it. Sign it again.`);

  run('git', 'tag', `v${version}`);
  run('git', 'push', 'origin', 'main', `v${version}`);
  // A draft first: it only goes public once what GitHub has is the same as what was built here.
  const args = existsSync(notes) ? ['--notes-file', notes] : ['--notes', notes];
  run('gh', 'release', 'create', `v${version}`, setup, `${setup}.sig`, '--draft', '--title', `Hizou ${version}`, ...args);
  const sent = JSON.parse(ask('gh', 'release', 'view', `v${version}`, '--json', 'assets')).assets.find((a) => a.name === name);
  if (sent?.digest !== 'sha256:' + createHash('sha256').update(data).digest('hex')) stop('GitHub has a different file. The release is still a draft.');
  run('gh', 'release', 'edit', `v${version}`, '--draft=false', '--latest');
}

/** The same check Hizou makes before it installs an update (src-tauri/src/update.rs): minisign, with the file's name signed too. */
function signed(data, sig) {
  const lines = (s) => Buffer.from(s, 'base64').toString().split('\n');
  const key = Buffer.from(lines(readFileSync('src-tauri/update-key.pub', 'utf8'))[1], 'base64');
  const [, first = '', comment = '', second = ''] = lines(sig);
  const own = Buffer.from(first, 'base64'), trusted = comment.trimEnd().replace(/^trusted comment: /, '');
  // Two letters for the kind, 8 bytes that name the key, then the key or the signature itself.
  if (own.length !== 74 || own.toString('latin1', 0, 2) !== 'ED' || !own.subarray(2, 10).equals(key.subarray(2, 10))) return false;
  const pub = createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), key.subarray(10)]), format: 'der', type: 'spki' });
  return verify(null, createHash('blake2b512').update(data).digest(), pub, own.subarray(10))
    && verify(null, Buffer.concat([own.subarray(10), Buffer.from(trusted)]), pub, Buffer.from(second, 'base64'))
    && trusted.split('\t').includes(`file:${name}`);
}
