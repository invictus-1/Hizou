// Hizou Setup front end. Plain JS: the Tauri API comes from window.__TAURI__.
import { dress, key, speak, tr } from './words.js';
import { anyWorld, gate, scene, worldOf } from './worlds.js';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const win = window.__TAURI__.window.getCurrentWindow();

const $ = (id) => document.getElementById(id);
const room = $('room');
const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
const wait = (ms) => new Promise((r) => setTimeout(r, reduced ? 0 : ms));

// What each part of the work is called, and the least time it stays on screen. Part n is over once
// the backend reports step n.
const INSTALL = [[key('Checking Hizou is closed'), 500], [key('Unpacking Hizou and its player'), 2400], [key('Adding shortcuts'), 600], [key('Finishing up'), 500]];
const REMOVE = [[key('Checking Hizou is closed'), 500], [key('Removing shortcuts'), 600], [key('Removing Hizou'), 1100], [key('Finishing up'), 500]];

let info, busy = false, retry = null;

/* ---------- the world ---------- */
// What comes in while Hizou installs, in order.
let pieces = [], world = 'dark';
function enter(w) {
  world = document.documentElement.dataset.theme = w;
  $('gate').className = $('place').className = '';
  $('place').innerHTML = scene(w);
  $('place').classList.add('ws', 'w-' + w);
  $('gate').innerHTML = gate(w);
  $('gate').classList.add('wg', 'w-' + w);
  pieces = [...document.querySelectorAll('.wk')].sort((x, y) => x.dataset.o - y.dataset.o);
}

function setProgress(f, removing) {
  const pct = Math.round(Math.min(1, f) * 100);
  $('pctNum').textContent = pct;
  $('pct').setAttribute('aria-valuenow', pct);
  const on = Math.round(pieces.length * (removing ? 1 - f : f));
  pieces.forEach((t, i) => t.classList.toggle('in', i < on));
}

/* ---------- screens ---------- */
function show(id, delay = 200) {
  document.querySelector('.screen.on')?.classList.remove('on');
  const next = $(id);
  next.style.setProperty('--wait', delay + 'ms');
  next.classList.add('on');
  setTimeout(() => next.querySelector('.btn-primary')?.focus({ preventScroll: true }), delay + 100);
}

/**
 * Runs the real work beside a paced timeline: each part stays up long enough to read, and none
 * finishes before the backend says so. Returns the error, or null.
 */
async function run(parts, removing, job) {
  let done = -1, at = 0, failed = null;
  const unlisten = await listen('progress', (e) => {
    if (e.payload.pct >= 1) done = Math.max(done, e.payload.step);
    else at = e.payload.pct;
  });
  const work = job().then(() => { done = 99; }, (e) => { failed = String(e); });
  const total = parts.reduce((n, p) => n + p[1], 0);
  let before = 0;
  for (let i = 0; i < parts.length && !failed; i++) {
    const [label, ms] = parts[i];
    $('progStep').textContent = tr(label);
    const start = performance.now();
    await new Promise((resolve) => {
      const tick = () => {
        if (failed) return resolve();
        const ready = done >= i;
        const t = Math.min(1, (performance.now() - start) / (reduced ? 1 : ms));
        // Never ahead of the unpacking itself.
        setProgress((before + ms * Math.min(t, ready ? 1 : Math.max(at, 0.02))) / total, removing);
        if (t >= 1 && ready) resolve(); else requestAnimationFrame(tick);
      };
      tick();
    });
    before += ms;
  }
  await work;
  unlisten();
  return failed;
}

/* ---------- flows ---------- */
async function go(removing) {
  if (busy) return;
  busy = true;
  $('btnClose').disabled = true;
  room.classList.remove('cheer', 'trouble');
  if (!removing) room.classList.remove('lit');
  const updating = info.mode === 'update';
  $('progTitle').textContent = removing ? tr('Packing up') : updating ? tr('Updating to {version}', { version: info.version }) : tr('Getting it ready');
  setProgress(0, removing);
  show('s-progress');
  await wait(400);
  const err = removing ? await run(REMOVE, true, () => invoke('uninstall')) : await run(INSTALL, false, () => invoke('install', { desktop: $('optDesktop').checked, world }));
  busy = false;
  $('btnClose').disabled = false;
  if (err) return fail(err, () => go(removing));
  await wait(450);
  if (removing) {
    room.classList.remove('lit');
    $('s-progress').classList.remove('on');
    await wait(700);
    document.body.classList.remove('open');
    $('gate').classList.remove('open');
    show('s-removed', 1100);
  } else if (updating) {
    room.classList.add('lit', 'cheer');
    $('progStep').textContent = tr('Opening Hizou');
    await wait(1300);
    launch();
  } else {
    room.classList.add('lit', 'cheer');
    $('doneLead').textContent = info.has_library ? tr('Your library is where you left it.') : tr('Open it to bring your Stash library over, or add a folder.');
    show('s-done');
  }
}

function fail(err, again) {
  retry = again;
  $('btnRetry').hidden = !again;
  room.classList.add('trouble');
  $('errTitle').textContent = err === 'in_use' ? tr('Hizou is open') : tr('Something went wrong');
  $('errText').textContent = err === 'in_use' ? tr('Close it, then try again.') : err;
  show('s-error');
}

/* ---------- wiring ---------- */
const quit = () => { if (!busy) invoke('quit'); };
const launch = () => invoke('launch').then(quit, (e) => fail(String(e), null));
$('btnMin').addEventListener('click', () => win.minimize());
$('btnClose').addEventListener('click', quit);
document.querySelectorAll('[data-act="close"]').forEach((b) => b.addEventListener('click', quit));
$('btnInstall').addEventListener('click', () => go(false));
$('btnRemove').addEventListener('click', () => go(true));
$('btnRetry').addEventListener('click', () => retry?.());
$('btnLaunch').addEventListener('click', launch);
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') quit(); });
document.addEventListener('contextmenu', (e) => e.preventDefault());

/** Is version a newer than b? */
const newer = (a, b) => { const [x, y] = [a, b].map((v) => v.split('.').map(Number)); const i = [0, 1, 2].find((n) => x[n] !== y[n]); return i !== undefined && x[i] > y[i]; };

async function start() {
  info = await invoke('info');
  speak(info.lang, info.words);
  dress();
  // A different world each time. Removing shows the one it came in with.
  enter(info.mode === 'uninstall' ? worldOf(info.world) : anyWorld(info.world));
  $('whereText').textContent = info.dir;
  $('libraryText').textContent = info.library;
  const removing = info.mode === 'uninstall';
  if (removing) {
    $('barTitle').textContent = tr('Uninstall Hizou');
    setProgress(0, true);
    room.classList.add('lit');
  } else if (info.mode === 'update') {
    $('barTitle').textContent = tr('Updating Hizou');
  } else {
    $('barTitle').textContent = tr('Hizou Setup {version}', { version: info.version });
    if (info.installed) {
      const same = info.installed === info.version, older = newer(info.installed, info.version), at = { old: info.installed, new: info.version };
      $('welcomeLead').textContent = same ? tr('Hizou {old} is already installed. Install it again to repair it. Your library stays.', at) : older ? tr("Hizou {old} is installed, and this is the older {new}. Your library stays, but you don't need this one.", at) : tr('Hizou {old} is installed. This updates it to {new}. Your library stays.', at);
      $('btnInstall').textContent = same ? tr('Reinstall') : older ? tr('Install the older one') : tr('Update');
    }
  }
  await document.fonts.ready;
  await win.show();
  // A moment with the doors shut, then they open.
  await wait(750);
  document.body.classList.add('open');
  $('gate').classList.add('open');
  if (info.mode === 'update') return go(false);
  show(removing ? 's-confirm' : 's-welcome', reduced ? 0 : 750);
}
start();
