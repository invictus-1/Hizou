// Hizou Setup front end. Plain JS: the Tauri API comes from window.__TAURI__.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const win = window.__TAURI__.window.getCurrentWindow();

const $ = (id) => document.getElementById(id);
const room = $('room');
const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
const wait = (ms) => new Promise((r) => setTimeout(r, reduced ? 0 : ms));

// What each part of the work is called, and the least time it stays on screen. Part n is over once
// the backend reports step n.
const INSTALL = [['Checking Hizou is closed', 500], ['Unpacking Hizou and its player', 2400], ['Adding shortcuts', 600], ['Finishing up', 500]];
const REMOVE = [['Checking Hizou is closed', 500], ['Removing shortcuts', 600], ['Removing Hizou', 1100], ['Finishing up', 500]];

let info, busy = false, retry = null;

/* ---------- the shelves ---------- */
const JADE = '#3fd6b0', PINE = '#1f7f6c', CREAM = '#e9e4d0', SLATE = '#5c7a80', DEEP = '#2f4d54', BRASS = '#c9a86a', INK = '#0a1012';
// Each is drawn standing on y = 0.
const THINGS = [
  // a tape
  (a, b) => `<rect x="-23" y="-30" width="46" height="30" rx="4" fill="${a}"/><rect x="-16" y="-23" width="32" height="13" rx="6.5" fill="${INK}"/><circle cx="-9" cy="-16.5" r="3.5" fill="${b}"/><circle cx="9" cy="-16.5" r="3.5" fill="${b}"/>`,
  // a picture
  (a, b) => `<rect x="-21" y="-46" width="42" height="46" rx="2" fill="${a}"/><rect x="-16" y="-41" width="32" height="36" fill="${INK}"/><path d="M-16-5v-9l10-11 9 10 5-5 8 8v7z" fill="${b}"/><circle cx="7" cy="-32" r="3.5" fill="${CREAM}"/>`,
  // books
  (a, b) => `<rect x="-21" y="-44" width="11" height="44" rx="1.5" fill="${a}"/><rect x="-9" y="-38" width="13" height="38" rx="1.5" fill="${b}"/><rect x="5" y="-47" width="9" height="47" rx="1.5" fill="${CREAM}"/><rect x="15" y="-41" width="7" height="41" rx="1.5" fill="${a}"/><path d="M-21-34h11M-9-10H4" stroke="${INK}" stroke-opacity=".4" stroke-width="2"/>`,
  // a tied box
  (a, b) => `<rect x="-21" y="-28" width="42" height="28" rx="2" fill="${a}"/><rect x="-23" y="-35" width="46" height="10" rx="2" fill="${a}"/><path d="M-23-25h46" stroke="${INK}" stroke-opacity=".35" stroke-width="1.5"/><rect x="-3" y="-35" width="6" height="35" fill="${b}"/>`,
  // a film reel
  (a, b) => `<circle cy="-23" r="23" fill="${a}"/><circle cy="-23" r="4" fill="${INK}"/>${[0, 1, 2, 3, 4].map((n) => `<circle cx="${(Math.sin(n * 1.2566) * 13).toFixed(1)}" cy="${(-23 - Math.cos(n * 1.2566) * 13).toFixed(1)}" r="5" fill="${INK}"/>`).join('')}<circle cy="-23" r="21.5" fill="none" stroke="${b}" stroke-width="2"/>`,
];
const PAIRS = [[JADE, CREAM], [SLATE, JADE], [CREAM, PINE], [PINE, BRASS], [DEEP, JADE], [BRASS, DEEP]];

/** Draws the shelves and returns the things on them, in the order they arrive: bottom shelf first. */
function stock() {
  const rows = [];
  let shelves = '', html = '', n = 0;
  [140, 228, 316].forEach((y, row) => {
    shelves += `<rect x="0" y="${y}" width="820" height="8" fill="#274046"/><rect x="0" y="${y + 8}" width="820" height="7" fill="#000" opacity=".3"/>`;
    for (let col = 0; col < 14; col++) {
      const x = 33 + col * 58;
      if (row === 0 && Math.abs(x - 410) < 70) continue; // the lantern hangs here
      const [a, b] = PAIRS[(n * 5 + row) % PAIRS.length];
      const far = Math.round(Math.hypot(x - 410, y - 90) * 1.5);
      html += `<g transform="translate(${x} ${y})"><g class="thing" style="--tilt:${n % 2 ? 14 : -14}deg;--far:${far}ms">${THINGS[(n * 3 + row * 2) % THINGS.length](a, b)}</g></g>`;
      rows.push({ n, key: (2 - row) * 100 + ((col * 5 + row * 3) % 14) });
      n++;
    }
  });
  for (const x of [4, 178, 352, 468, 642, 816]) shelves += `<rect x="${x - 3}" y="${x > 340 && x < 480 ? 140 : 36}" width="6" height="${x > 340 && x < 480 ? 200 : 304}" fill="#1d3237"/>`;
  $('shelves').innerHTML = shelves;
  $('things').innerHTML = html;
  const all = [...document.querySelectorAll('.thing')];
  return rows.sort((a, b) => a.key - b.key).map((r) => all[r.n]);
}
const things = stock();

function setProgress(f, removing) {
  const pct = Math.round(Math.min(1, f) * 100);
  $('pctNum').textContent = pct;
  $('pct').setAttribute('aria-valuenow', pct);
  const on = Math.round(things.length * (removing ? 1 - f : f));
  things.forEach((t, i) => t.classList.toggle('in', i < on));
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
    $('progStep').textContent = label;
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
  $('progTitle').textContent = removing ? 'Clearing the shelves' : updating ? `Updating to ${info.version}` : 'Filling the shelves';
  setProgress(0, removing);
  show('s-progress');
  await wait(400);
  const err = removing ? await run(REMOVE, true, () => invoke('uninstall')) : await run(INSTALL, false, () => invoke('install', { desktop: $('optDesktop').checked }));
  busy = false;
  $('btnClose').disabled = false;
  if (err) return fail(err, () => go(removing));
  await wait(450);
  if (removing) {
    room.classList.remove('lit');
    $('s-progress').classList.remove('on');
    await wait(700);
    document.body.classList.remove('open');
    show('s-removed', 1100);
  } else if (updating) {
    room.classList.add('lit', 'cheer');
    $('progStep').textContent = 'Opening Hizou';
    await wait(1300);
    launch();
  } else {
    room.classList.add('lit', 'cheer');
    $('doneLead').textContent = info.has_library ? 'Your library is where you left it.' : 'Open it to bring your Stash library over, or add a folder.';
    show('s-done');
  }
}

function fail(err, again) {
  retry = again;
  $('btnRetry').hidden = !again;
  room.classList.add('trouble');
  $('errTitle').textContent = err === 'in_use' ? 'Hizou is open' : 'Something went wrong';
  $('errText').textContent = err === 'in_use' ? 'Close it, then try again.' : err;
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

async function start() {
  info = await invoke('info');
  $('whereText').textContent = info.dir;
  $('libraryText').textContent = info.library;
  const removing = info.mode === 'uninstall';
  if (removing) {
    $('barTitle').textContent = 'Uninstall Hizou';
    setProgress(0, true);
    room.classList.add('lit');
  } else if (info.mode === 'update') {
    $('barTitle').textContent = 'Updating Hizou';
  } else {
    $('barTitle').textContent = `Hizou Setup ${info.version}`;
    if (info.installed) {
      const same = info.installed === info.version;
      $('welcomeLead').textContent = same ? `Hizou ${info.installed} is already installed. Install it again to repair it. Your library stays.` : `Hizou ${info.installed} is installed. This updates it to ${info.version}. Your library stays.`;
      $('btnInstall').textContent = same ? 'Reinstall' : 'Update';
    }
  }
  await document.fonts.ready;
  await win.show();
  // A moment with the doors shut, then they open.
  await wait(750);
  document.body.classList.add('open');
  if (info.mode === 'update') return go(false);
  show(removing ? 's-confirm' : 's-welcome', reduced ? 0 : 750);
}
start();
