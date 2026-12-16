// The worlds: each has a way in (the gate) and a place behind it (the scene). The app and the
// installer both draw them from here. Everything is plain markup; worlds.css makes it move.
//
// `.wk` pieces come in one after another while Hizou installs, and the rest lights up with `.lit`.
// Whatever keeps moving is a layer of its own outside the big drawing, so nothing is drawn twice.

export const WORLDS = {
  dark: 'Storehouse', shrine: 'Shrine at night', train: 'Night train', sea: 'Deep sea', moon: 'Moon castle', snow: 'Snowed-in inn', neon: 'Neon city', steam: 'Clockwork', velvet: 'Crimson manor',
};
export const worldOf = (theme) => (theme in WORLDS ? theme : 'dark');
export const anyWorld = (not) => { const all = Object.keys(WORLDS).filter((w) => w !== not); return all[Math.floor(Math.random() * all.length)]; };

const W = 1600, H = 400;
/** The same "random" numbers every time, so a place always looks like itself. */
const dice = (seed) => () => { seed = (seed * 16807) % 2147483647; return (seed - 1) / 2147483646; };
const each = (n, f) => Array.from({ length: n }, (_, i) => f(i)).join('');
const svg = (body, cls = 'ws-art', box = `0 0 ${W} ${H}`, fit = 'xMidYMax slice') => `<svg class="${cls}" viewBox="${box}" preserveAspectRatio="${fit}" aria-hidden="true">${body}</svg>`;
const at = (x, y, body, s = 1) => `<g transform="translate(${x} ${y})${s === 1 ? '' : ` scale(${s})`}">${body}</g>`;
/** One piece of the work: `order` says when it comes in. */
const wk = (order, body, cls = '') => `<g class="wk ${cls}" data-o="${Math.round(order)}" style="--far:${Math.round(order % 100) * 9}ms">${body}</g>`;
const fade = (id, stops, x2 = 0, y2 = 1) => `<linearGradient id="${id}" x1="0" y1="0" x2="${x2}" y2="${y2}">${stops.map(([o, c, a = 1]) => `<stop offset="${o}" stop-color="${c}" stop-opacity="${a}"/>`).join('')}</linearGradient>`;
const ball = (id, stops) => `<radialGradient id="${id}">${stops.map(([o, c, a = 1]) => `<stop offset="${o}" stop-color="${c}" stop-opacity="${a}"/>`).join('')}</radialGradient>`;
const stars = (n, seed, h) => { const r = dice(seed); return each(n, () => `<circle cx="${(r() * W).toFixed(0)}" cy="${(r() * h).toFixed(0)}" r="${(0.5 + r() * 1.1).toFixed(1)}" fill="#fff" opacity="${(0.25 + r() * 0.65).toFixed(2)}"/>`); };
const ridge = (seed, base, tall, step, fill) => { const r = dice(seed); let d = `M0 ${H}V${base}`; for (let x = 0; x <= W; x += step) d += `Q${x + step / 2} ${(base - r() * tall).toFixed(0)} ${x + step} ${(base - r() * tall * 0.35).toFixed(0)}`; return `<path d="${d}V${H}z" fill="${fill}"/>`; };

/* ---------- Storehouse ---------- */
// The plain themes put their own colours on the shelves (src/styles/themes.css).
const JADE = 'var(--shelf-a, #3fd6b0)', PINE = 'var(--shelf-b, #1f7f6c)', CREAM = '#e9e4d0', SLATE = 'var(--shelf-c, #5c7a80)', DEEP = 'var(--shelf-d, #2f4d54)', BRASS = '#c9a86a', INK = '#0a1012';
// Each is drawn standing on y = 0.
const tape = (a, b) => `<rect x="-23" y="-30" width="46" height="30" rx="4" fill="${a}"/><rect x="-16" y="-23" width="32" height="13" rx="6.5" fill="${INK}"/><circle cx="-9" cy="-16.5" r="3.5" fill="${b}"/><circle cx="9" cy="-16.5" r="3.5" fill="${b}"/>`;
const picture = (a, b) => `<rect x="-21" y="-46" width="42" height="46" rx="2" fill="${a}"/><rect x="-16" y="-41" width="32" height="36" fill="${INK}"/><path d="M-16-5v-9l10-11 9 10 5-5 8 8v7z" fill="${b}"/><circle cx="7" cy="-32" r="3.5" fill="${CREAM}"/>`;
const books = (a, b) => `<rect x="-21" y="-44" width="11" height="44" rx="1.5" fill="${a}"/><rect x="-9" y="-38" width="13" height="38" rx="1.5" fill="${b}"/><rect x="5" y="-47" width="9" height="47" rx="1.5" fill="${CREAM}"/><rect x="15" y="-41" width="7" height="41" rx="1.5" fill="${a}"/>`;
const box = (a, b) => `<rect x="-21" y="-28" width="42" height="28" rx="2" fill="${a}"/><rect x="-23" y="-35" width="46" height="10" rx="2" fill="${a}"/><path d="M-23-25h46" stroke="${INK}" stroke-opacity=".35" stroke-width="1.5"/><rect x="-3" y="-35" width="6" height="35" fill="${b}"/>`;
const reel = (a, b) => `<circle cy="-23" r="23" fill="${a}"/><circle cy="-23" r="4" fill="${INK}"/>${each(5, (n) => `<circle cx="${(Math.sin(n * 1.2566) * 13).toFixed(1)}" cy="${(-23 - Math.cos(n * 1.2566) * 13).toFixed(1)}" r="5" fill="${INK}"/>`)}<circle cy="-23" r="21.5" fill="none" stroke="${b}" stroke-width="2"/>`;
const heart = (a, b) => `<rect x="-22" y="-9" width="44" height="9" rx="2" fill="${b}"/><path d="M0-11C-10-19-20-27-20-37a10 10 0 0 1 20-5 10 10 0 0 1 20 5C20-27 10-19 0-11z" fill="${a}"/>`;
const glass = (a, b) => `<path d="M-13-42h26L2-23 13-4h-26L-2-23z" fill="${a}" fill-opacity=".45"/><path d="M-8-33H8L0-23zM-11-5h22L0-14z" fill="${b}"/><rect x="-18" y="-47" width="36" height="6" rx="2" fill="${b}"/><rect x="-18" y="-6" width="36" height="6" rx="2" fill="${b}"/>`;
// A wooden tag on its cord, hanging from the shelf above.
const label = (a, b) => `<path d="M0-70v22" stroke="${b}" stroke-width="2.5"/><path d="M-19-40L0-52l19 12v30h-38z" fill="${a}"/><circle cy="-42" r="3" fill="${INK}"/><path d="M-10-29h20M-10-21h13" stroke="${INK}" stroke-opacity=".5" stroke-width="2.5"/>`;
export const THINGS = { tape, picture, books, box, reel, heart, glass, label };
const pairs = ([a, b, c, d, e, f]) => [[a, b], [d, a], [b, c], [c, f], [e, a], [f, e]];
export const PAIRS = pairs([JADE, CREAM, PINE, SLATE, DEEP, BRASS]);
const COLORS = {
  shrine: ['#ff7a59', '#ffe3d6', '#a92c20', '#7a6fae', '#4a3f7c', '#f4b3cb'], train: ['#e8b25e', '#f3e3c2', '#a8552f', '#5b7f94', '#31576b', '#b98d4b'], sea: ['#4fdcd8', '#e2fbff', '#1c7d8c', '#ff9fd2', '#22507a', '#ffd27a'],
  moon: ['#ecc46a', '#fbf0d2', '#a97f33', '#8d8bc4', '#3c4488', '#e98f6a'], snow: ['#8fc1f2', '#f6eee0', '#3f5f86', '#d98a52', '#7a4a2c', '#f0c98a'], neon: ['#29e6ff', '#f5e8ff', '#ff3d9a', '#8f6bff', '#4a2a86', '#ffe14a'],
  steam: ['#e08d45', '#f1e4c6', '#8a5f2c', '#a98a68', '#6b3a1c', '#c98f45'], velvet: ['#e5384f', '#f7e4dc', '#8e1526', '#9b7076', '#4a1520', '#cfa75a'],
};
/** What's behind the doors comes in the world's colours. */
export const palette = (world) => (COLORS[world] ? pairs(COLORS[world]) : PAIRS);

function storehouse() {
  const all = [tape, picture, books, box, reel];
  let out = '', n = 0;
  [130, 260, 390].forEach((y, row) => {
    out += `<rect y="${y}" width="${W}" height="10" class="ws-plank"/><rect y="${y + 10}" width="${W}" height="8" opacity=".25"/>`;
    for (let col = 0; col < 20; col++) {
      const x = 40 + col * 80, [a, b] = PAIRS[(n * 5 + row) % PAIRS.length];
      n++;
      if (Math.abs(x - 800) < 100) continue; // the lantern hangs here
      out += at(x, y, wk((2 - row) * 100 + ((col * 7 + row * 3) % 20) * 4, all[(n * 3 + row * 2) % all.length](a, b), 'wk-drop'), 1.4);
    }
  });
  return svg(out) + `<div class="ws-lantern">${svg(`<path d="M0-900V52" stroke="#4d6468" stroke-width="2"/><rect x="-16" y="50" width="32" height="7" rx="2" fill="${BRASS}"/><rect class="ws-paper" x="-27" y="57" width="54" height="66" rx="20"/><path d="M-25 73h50M-27 90h54M-25 107h50" stroke="${INK}" stroke-opacity=".22" stroke-width="1.5"/><rect x="-16" y="123" width="32" height="7" rx="2" fill="${BRASS}"/><path d="M0 130v16" stroke="${JADE}" stroke-width="3" stroke-linecap="round"/>`, 'ws-hang', '-60 0 120 150', 'xMidYMax meet')}</div>`;
}

/* ---------- Shrine at night ---------- */
const RED = '#e2492f', DUSK = '#a92c20';
const torii = (w, h, t) => `<path d="M${-w * 0.36} ${-h * 0.8}L${-w * 0.41} 0h${t * 1.3}L${-w * 0.36 + t} ${-h * 0.8}zM${w * 0.36} ${-h * 0.8}L${w * 0.41} 0h${-t * 1.3}L${w * 0.36 - t} ${-h * 0.8}z" fill="${RED}"/>
  <rect x="${-w * 0.45}" y="${-h * 0.7}" width="${w * 0.9}" height="${t * 0.85}" fill="${RED}"/><rect x="${-t * 0.5}" y="${-h * 0.88}" width="${t}" height="${h * 0.2}" fill="${DUSK}"/>
  <path d="M${-w * 0.53} ${-h * 0.98}Q0 ${-h * 0.84} ${w * 0.53} ${-h * 0.98}L${w * 0.5} ${-h * 0.86}Q0 ${-h * 0.76} ${-w * 0.5} ${-h * 0.86}z" fill="${RED}"/><path d="M${-w * 0.55} ${-h * 1.03}Q0 ${-h * 0.88} ${w * 0.55} ${-h * 1.03}L${w * 0.53} ${-h * 0.97}Q0 ${-h * 0.83} ${-w * 0.53} ${-h * 0.97}z" fill="#1b1426"/>
  <rect x="${-w * 0.415}" y="${-t * 1.5}" width="${t * 1.7}" height="${t * 1.5}" fill="#1b1426"/><rect x="${w * 0.415 - t * 1.7}" y="${-t * 1.5}" width="${t * 1.7}" height="${t * 1.5}" fill="#1b1426"/>`;
const stone = `<path d="M-16 0h32l-4-9h-24zM-5-9h10v-26H-5zM-14-35h28l-3-7h-22z" fill="#4b5073"/><rect x="-10" y="-62" width="20" height="20" fill="#343857"/><rect class="lamp" x="-6" y="-59" width="12" height="14" fill="#ffc46b"/><path d="M-21-61Q0-69 21-61L9-74H-9z" fill="#4b5073"/><circle cy="-77" r="4" fill="#4b5073"/><circle class="lamp" cy="-52" r="44" fill="url(#ws-lamp)"/>`;
const tree = (h) => `<path d="M0 0v${-h}" stroke="#0a0c1c" stroke-width="9"/>${each(6, (i) => { const y = -h * (0.18 + i * 0.15), s = (1 - i * 0.13) * h * 0.3; return `<path d="M0 ${y - s * 0.9}L${s} ${y}Q0 ${y - s * 0.22} ${-s} ${y}z" fill="#0d1024"/>`; })}`;
function shrine() {
  const r = dice(7);
  const bloom = (x, y, s, n, seed) => { const q = dice(seed); return each(n, () => `<circle cx="${(x + (q() + q() - 1) * s * 1.6).toFixed(0)}" cy="${(y + (q() + q() - 1) * s * 0.7).toFixed(0)}" r="${(s * (0.1 + q() * 0.13)).toFixed(1)}" fill="${['#f4b3cb', '#e58fb0', '#ffd5e2', '#c9688f'][Math.floor(q() * 4)]}"/>`); };
  const lamps = each(18, (i) => { const side = i % 2 ? 1 : -1, n = Math.floor(i / 2), x = 800 + side * (250 + n * 66), y = 352 + (n % 2) * 12; return at(x, y, wk(n * 24 + (i % 2) * 8, stone, 'wk-lamp'), 0.95 + (n % 2) * 0.12); });
  return svg(`<defs>${fade('ws-sky', [[0, '#080b20'], [0.5, '#1f1d48'], [0.82, '#5a315f'], [1, '#8a4560']])}${ball('ws-moon', [[0, '#fff3d6', 0.55], [0.4, '#f7c9c0', 0.16], [1, '#f7c9c0', 0]])}${ball('ws-lamp', [[0, '#ffc46b', 0.5], [1, '#ffb050', 0]])}</defs>
    <rect width="${W}" height="${H}" fill="url(#ws-sky)"/>${stars(150, 11, 250)}<circle cx="1085" cy="150" r="170" fill="url(#ws-moon)"/><circle cx="1085" cy="150" r="46" fill="#fdeed0"/><circle cx="1072" cy="140" r="8" fill="#ecd8b6"/><circle cx="1098" cy="163" r="12" fill="#ecd8b6"/>
    ${ridge(5, 290, 120, 200, '#2a2350')}${ridge(21, 325, 90, 140, '#1a1a3c')}
    ${each(16, (i) => { const x = i < 8 ? i * 62 - 20 : 1140 + (i - 8) * 66; return at(x, 350 + r() * 12, tree(150 + r() * 110)); })}
    <path d="M620 400L716 318h168L980 400z" fill="#2c2d50"/>${each(5, (i) => `<rect x="${704 - i * 19}" y="${326 + i * 15}" width="${192 + i * 38}" height="4" fill="#454873"/>`)}
    ${at(800, 322, torii(150, 120, 12))}${at(800, 366, torii(300, 258, 24))}
    <rect y="362" width="640" height="40" fill="#14152e"/><rect x="960" y="362" width="640" height="40" fill="#14152e"/>${lamps}
    <path d="M-10 20Q130 60 250 48T470 96M120 46Q180 90 176 130M300 54Q340 20 400 22" fill="none" stroke="#2a1626" stroke-width="9" stroke-linecap="round"/>${bloom(60, 34, 90, 46, 3)}${bloom(210, 70, 90, 50, 4)}${bloom(390, 60, 90, 50, 5)}${bloom(470, 100, 46, 24, 6)}
    <path d="M1610 30Q1500 70 1400 52T1260 70" fill="none" stroke="#2a1626" stroke-width="8" stroke-linecap="round"/>${bloom(1520, 46, 100, 54, 8)}${bloom(1370, 58, 76, 40, 9)}`)
    + each(14, (i) => `<i class="ws-petal" style="left:${(i * 37 + 5) % 100}%;--t:${9 + (i % 5) * 2.3}s;--d:-${(i * 1.9).toFixed(1)}s;--x:${8 + (i % 4) * 5}vw"></i>`)
    + each(12, (i) => `<i class="ws-fly" style="left:${(i * 29 + 8) % 96}%;top:${58 + (i * 17) % 38}%;--t:${5 + (i % 4) * 1.7}s;--d:-${(i * 1.3).toFixed(1)}s"></i>`);
}

/* ---------- Night train ---------- */
function train() {
  const r = dice(17);
  // Each strip is two copies side by side, so sliding it half its width never shows a seam.
  const strip = (cls, body) => `<div class="ws-strip ${cls}">${svg(body, '', `0 0 ${W} ${H}`, 'none')}${svg(body, '', `0 0 ${W} ${H}`, 'none')}</div>`;
  const hills = (seed, y, tall, fill) => { const q = dice(seed); const p = Array.from({ length: 9 }, () => y - q() * tall); p[8] = p[0]; let d = `M0 ${H}V${p[0]}`; for (let i = 1; i < 9; i++) d += `C${i * 200 - 120} ${p[i - 1]} ${i * 200 - 80} ${p[i]} ${i * 200} ${p[i]}`; return `<path d="${d}V${H}z" fill="${fill}"/>`; };
  const town = each(26, (i) => { const x = 20 + i * 60, h = 14 + r() * 34, w = 24 + r() * 22; return `<path d="M${x} 330v${-h}l${w / 2} -11 ${w / 2} 11v${h}z" fill="#0b121d"/>${each(2, (k) => r() > 0.3 ? `<rect x="${x + 5 + k * (w / 2 - 2)}" y="${(330 - h + 7).toFixed(0)}" width="6" height="7" fill="${r() > 0.25 ? '#ffce7a' : '#9fd4ff'}"/>` : '')}`; });
  const poles = each(3, (i) => `<rect x="${200 + i * 533}" y="60" width="7" height="340" fill="#060a11"/><rect x="${170 + i * 533}" y="92" width="67" height="5" fill="#060a11"/>`) + each(3, (i) => `<path d="M${-333 + i * 533} 94q266 46 533 0M${-333 + i * 533} 108q266 46 533 0" fill="none" stroke="#060a11" stroke-width="2"/>`) + `<path d="M1266 94q167 40 334 22M1266 108q167 40 334 22" fill="none" stroke="#060a11" stroke-width="2"/>`;
  const BAGS = [['#a8552f', '#e7b76c'], ['#31576b', '#d9c9a0'], ['#7c2f3a', '#e0b070'], ['#4e6340', '#d8c48c'], ['#8c6a3d', '#3a2413'], ['#3d3f63', '#c8b78a']];
  const bag = (i, w, h, [a, b]) => (i % 4 === 3 ? `<ellipse cy="${-h / 2}" rx="${w / 2}" ry="${h / 2}" fill="${a}"/><path d="M${-w / 2} ${-h / 2}h${w}" stroke="${b}" stroke-width="5"/>`
    : `<path d="M-11 ${-h}v-7h22v7" fill="none" stroke="${b}" stroke-width="4"/><rect x="${-w / 2}" y="${-h}" width="${w}" height="${h}" rx="5" fill="${a}"/><path d="M${-w / 4} ${-h}v${h}M${w / 4} ${-h}v${h}" stroke="${b}" stroke-width="4"/>`);
  const pane = (x) => `M${x + 22} 152h316q22 0 22 22v158q0 22-22 22H${x + 22}q-22 0-22-22V174q0-22 22-22z`;
  const X = [-170, 230, 620, 1010, 1410], lamps = each(13, (i) => at(62 + i * 123, 134, wk(300 + i * 7, '<path d="M0-22v14" stroke="#b98d4b" stroke-width="3"/><circle r="11" fill="#5a5348"/><circle class="lamp" r="11" fill="#ffe3ad"/><circle class="lamp" r="62" fill="url(#ws-lamp)"/>', 'wk-lamp')));
  let bags = ''; for (let i = 0, x = 30; x < 1580; i++) { const w = 44 + r() * 34, h = 26 + r() * 22; bags += at(x + w / 2, 108, wk((i * 37) % 290, bag(i, w, h, BAGS[i % BAGS.length]), 'wk-drop')); x += w + 14 + r() * 30; }
  return `<div class="ws-out">${svg(`<defs>${fade('ws-sky', [[0, '#081322'], [0.55, '#173252'], [0.85, '#3c5a78'], [1, '#6f7d86']])}</defs><rect width="${W}" height="${H}" fill="url(#ws-sky)"/>${stars(130, 23, 270)}<circle cx="930" cy="206" r="22" fill="#f6edd2"/>`)}
    ${strip('far', hills(3, 310, 70, '#132a40'))}${strip('mid', hills(9, 342, 40, '#0c1a29') + town + '<rect y="328" width="1600" height="80" fill="#09111b"/>')}${strip('near', poles)}</div>`
    + svg(`<defs>${ball('ws-lamp', [[0, '#ffdf9e', 0.42], [1, '#ffcf80', 0]])}${fade('ws-wall', [[0, '#2b2018'], [1, '#49311f']])}</defs><path fill="url(#ws-wall)" fill-rule="evenodd" d="M0 0h${W}v${H}H0z${X.map(pane).join('')}"/>
      ${X.map((x) => `<path d="${pane(x)}" fill="none" stroke="#b98d4b" stroke-width="7"/><path d="M${x} 224h360" stroke="#8a673a" stroke-width="5"/><path d="M${x + 60} 160l-50 180M${x + 90} 160l-50 180" stroke="#fff" stroke-opacity=".05" stroke-width="14"/>`).join('')}
      <rect y="368" width="${W}" height="8" fill="#8a673a"/><rect y="376" width="${W}" height="30" fill="#33221a"/>${bags}<path d="M0 110h${W}" stroke="#c89a55" stroke-width="5"/>${each(17, (i) => `<path d="M${i * 100} 110v16h-18" fill="none" stroke="#8a673a" stroke-width="4"/>`)}${lamps}`);
}

/* ---------- Neon city ---------- */
const NEON = ['#29e6ff', '#ff3d9a', '#ffe14a', '#8f6bff', '#3dffa8'];
function neon() {
  const GROUND = 380, DARK = '#0d0818', f = (n) => n.toFixed(0);
  /** A row of buildings. `roofs` collects where they stand, for what goes on them. */
  const block = (seed, lo, hi, w0, fill, lights, edge = '', roofs = []) => {
    const r = dice(seed); let out = '';
    for (let x = -10, n = 0; x < W; n++) {
      const w = w0 + r() * w0, h = lo + r() * (hi - lo), y = GROUND - h;
      out += `<rect x="${f(x)}" y="${f(y)}" width="${f(w)}" height="${f(h)}" fill="${fill}"/>`;
      roofs.push([x, y, w]);
      const window = (a, b, ww, hh) => { const c = r() > 0.82 ? NEON[Math.floor(r() * 3)] : r() > 0.45 ? '#c9b8ff' : '#ffd9a0'; return `<rect x="${f(a)}" y="${f(b)}" width="${ww}" height="${hh}" fill="${c}" opacity="${(0.2 + r() * 0.55).toFixed(2)}"/>`; };
      if (edge && n % 3 === 1) { // offices: long rows of light
        for (let b2 = y + 12; b2 < GROUND - 6; b2 += 13) { out += `<path d="M${f(x + 7)} ${f(b2 + 8)}h${f(w - 14)}" stroke="#000" stroke-opacity=".3" stroke-width="2"/>`; for (let a2 = x + 8; a2 < x + w - 24; a2 += 19) if (r() < lights * 1.5) out += window(a2, b2, 16, 4.5); }
      } else for (let a2 = x + 7; a2 < x + w - 9; a2 += 11) for (let b2 = y + 11; b2 < GROUND - 4; b2 += 14) if (r() < lights) { out += window(a2, b2, 5, 7); if (edge && r() > 0.86) out += `<rect x="${f(a2 - 1)}" y="${f(b2 + 8)}" width="8" height="4" fill="#3b2463"/>`; }
      if (edge) out += `<rect x="${f(x + w * 0.8)}" y="${f(y)}" width="${f(w * 0.2)}" height="${f(h)}" fill="#05030c" opacity=".38"/><path d="M${f(x)} ${GROUND}V${f(y)}" stroke="${edge}" stroke-width="1.5"/><rect x="${f(x - 2)}" y="${f(y - 3)}" width="${f(w + 4)}" height="5" fill="${edge}"/>${n % 4 === 2 ? `<path d="M${f(x + 3)} ${f(y + 6)}V${GROUND}" stroke="${NEON[n % 5]}" stroke-width="2" opacity=".75"/>` : ''}`;
      else if (r() > 0.45) { const t = y - 14 - r() * 26; out += `<path d="M${f(x + w / 2)} ${f(y)}V${f(t)}" stroke="${fill}" stroke-width="3"/><circle cx="${f(x + w / 2)}" cy="${f(t)}" r="6" fill="#ff4455" opacity=".25"/><circle cx="${f(x + w / 2)}" cy="${f(t)}" r="2" fill="#ff6a75"/>`; }
      x += w + 3;
    }
    return out;
  };
  const r = dice(41), SIGNS = ['秘蔵', '動画', '画像', '深夜', '電脳', '夜市', '喫茶', '映画', '酒場', '書店'], roofs = [];
  const middle = block(77, 105, 246, 62, '#190c31', 0.3, '#4a2c7a', roofs);
  let n = 0;
  const sign = (x, y, body) => { const i = n++; return at(f(x), f(y), wk((i * 53) % 400, `<ellipse class="lamp" rx="62" ry="76" cy="12" fill="url(#ws-n${(i * 3) % NEON.length})"/>${body(NEON[(i * 3) % NEON.length])}`, 'wk-sign')); };
  /** Fixed to the front of a building. */
  const front = (x, y, text) => sign(x, y + 38, (c) => `<rect x="-17" y="-24" width="34" height="${text.length * 28 + 12}" rx="4" fill="${DARK}" stroke="${c}" stroke-width="3"/>${[...text].map((t, k) => `<text y="${3 + k * 28}" text-anchor="middle" font-size="25" font-weight="700" font-family="Yu Gothic UI, Meiryo, sans-serif" fill="${c}">${t}</text>`).join('')}`);
  /** Standing on a roof. */
  const roof = (x, y, k) => sign(x, y - 32, (c) => `<path d="M-13 8V30M13 8V30M-13 12l26 16M13 12l-26 16" stroke="#7a59b0" stroke-width="2" fill="none"/>${k ? `<rect x="-26" y="-14" width="52" height="24" rx="12" fill="${DARK}" stroke="${c}" stroke-width="4"/><path d="M-14-2h28" stroke="${c}" stroke-width="5"/>` : `<path d="M-22 8L0-28 22 8z" fill="${DARK}" stroke="${c}" stroke-width="4"/><circle cy="-4" r="5" fill="none" stroke="${c}" stroke-width="3"/>`}`);
  /** A water tank, or fans and an aerial, where there's no sign. */
  const top = (x, y, k) => at(f(x), f(y - 2), k ? '<path d="M-11 0v-9M11 0v-9M0 0v-9" stroke="#4a2c7a" stroke-width="2.5"/><rect x="-15" y="-31" width="30" height="23" rx="2" fill="#2d1853"/><path d="M-17-30L0-40 17-30z" fill="#4a2c7a"/><path d="M-15-20h30" stroke="#4a2c7a" stroke-width="2"/>'
    : '<rect x="-24" y="-11" width="20" height="11" fill="#2d1853"/><circle cx="-14" cy="-5.5" r="3.5" fill="none" stroke="#5b3d8c" stroke-width="1.5"/><rect x="0" y="-8" width="14" height="8" fill="#37205f"/><path d="M22 0v-34M16-28h12M18-21h8" stroke="#4a2c7a" stroke-width="2"/>');
  const signs = roofs.map(([x, y, w], i) => {
    const text = SIGNS[i % SIGNS.length], left = Math.max(x, 0), right = Math.min(x + w, W), mid = (left + right) / 2;
    if (right - left < 44) return '';
    if (302 - y - 14 < text.length * 28 + 12) return roof(mid, y, i % 2);
    if (right - left > 92 && r() > 0.35) return top(mid, y, i % 2) + front(left + 27, y, text) + front(right - 27, y, SIGNS[(i + 5) % SIGNS.length].slice(0, 2));
    return (i % 3 === 1 ? roof(mid, y, i % 2) : top(mid, y, i % 2)) + front(mid, y, text);
  }).join('');
  // Cables from roof to roof, and the shops along the street.
  const cables = roofs.slice(1).map(([x, y, w], i) => { const [a, b, c] = roofs[i]; return i % 2 ? '' : `<path d="M${f(a + c * 0.7)} ${f(b)}Q${f(x)} ${f(Math.max(b, y) + 34)} ${f(x + w * 0.35)} ${f(y)}" fill="none" stroke="#6a4a9e" stroke-opacity=".6" stroke-width="1.2"/>`; }).join('');
  const shops = []; block(93, 42, 70, 96, DARK, 0, '', shops);
  const street = shops.map(([x, y, w], i) => {
    const c = NEON[(i * 2 + 1) % 5], n2 = Math.floor((w - 12) / 12);
    return `<rect x="${f(x)}" y="${f(y)}" width="${f(w)}" height="${f(GROUND - y)}" fill="${DARK}"/><path d="M${f(x)} ${f(y)}h${f(w)}" stroke="#3a2263" stroke-width="2"/>`
      + `<rect x="${f(x + 10)}" y="${GROUND - 25}" width="${f(w - 46)}" height="25" fill="${i % 2 ? '#ffcf8a' : '#bfe9ff'}" opacity=".5"/>${each(Math.floor((w - 46) / 22), (k) => `<path d="M${f(x + 10 + k * 22)} ${GROUND - 25}v25" stroke="${DARK}" stroke-width="2"/>`)}<rect x="${f(x + w - 28)}" y="${GROUND - 24}" width="15" height="24" fill="${c}" opacity=".35"/>`
      + each(n2, (k) => `<path d="M${f(x + 6 + k * 12)} ${GROUND - 34}h12v8a6 4 0 0 1-12 0z" fill="${k % 2 ? '#2d1853' : c}" opacity=".85"/>`)
      + (i % 2 ? each(3, (k) => `<circle cx="${f(x + 24 + k * 26)}" cy="${GROUND - 18}" r="10" fill="#ff5a3d" opacity=".25"/><ellipse cx="${f(x + 24 + k * 26)}" cy="${GROUND - 18}" rx="4.5" ry="5.5" fill="#ff6a4d"/>`) : '');
  }).join('');
  const wet = `<rect y="${GROUND}" width="${W}" height="${H - GROUND}" fill="#0c0719"/><path d="M0 ${GROUND}h${W}" stroke="#5b3d8c" stroke-width="1.5"/>${each(34, (i) => `<ellipse cx="${f(r() * W)}" cy="${f(GROUND + 5 + r() * 12)}" rx="${f(18 + r() * 46)}" ry="${(0.8 + r() * 1.6).toFixed(1)}" fill="${NEON[i % 5]}" opacity="${(0.18 + r() * 0.3).toFixed(2)}"/>`)}`;
  // Rain: drawn once, with a second copy below and a little to the left, so sliding from one to the other never ends.
  const rain = (cls, seed, count, long, wide) => {
    const d = dice(seed);
    return `<i class="ws-rain ${cls}">${svg(each(count, () => { const x = d() * 1760 - 20, y = d() * 400, l = long * (0.6 + d() * 0.8), c = d() > 0.8 ? NEON[Math.floor(d() * 5)] : '#cfe9ff', o = (0.35 + d() * 0.65).toFixed(2); return [[0, 0], [-60, 400], [60, -400]].map(([a, b]) => `<path d="M${f(x + a)} ${f(y + b)}l${(-l * 0.15).toFixed(1)} ${f(l)}" stroke="${c}" stroke-opacity="${o}" stroke-width="${wide}" stroke-linecap="round"/>`).join(''); }), 'ws-drops', '0 0 1600 800', 'none')}</i>`;
  };
  const walker = (i) => `<i class="ws-walker" style="--t:${46 + i * 13}s;--d:-${i * 17 + 5}s;${i % 2 ? 'animation-direction:reverse' : ''}">${svg(`<path d="M14 21h8l2 17h-4l-2-10-2 10h-4z" fill="#05030c"/><circle cx="18" cy="17" r="4" fill="#05030c"/><path d="M18 22V5" stroke="#05030c" stroke-width="1.5"/><path d="M3 13a15 11 0 0 1 30 0q-4-3-7.500 0-3.500-3-7.500 0-4-3-7.500 0Q7 10 3 13z" fill="${NEON[(i * 2 + 1) % 5]}" opacity=".9"/>`, '', '0 0 36 40', 'xMidYMax meet')}</i>`;
  return svg(`<defs>${fade('ws-sky', [[0, '#070512'], [0.5, '#1c0d38'], [0.85, '#5a1a63'], [1, '#b02d78']])}${fade('ws-haze', [[0, '#d63a8c', 0], [1, '#d63a8c', 0.42]])}${NEON.map((c, i) => ball(`ws-n${i}`, [[0, c, 0.4], [1, c, 0]])).join('')}</defs><rect width="${W}" height="${H}" fill="url(#ws-sky)"/>${stars(50, 31, 130)}
    <circle cx="800" cy="196" r="120" fill="#ff3d9a" opacity=".55"/>${each(7, (i) => `<rect x="670" y="${146 + i * 23}" width="260" height="${3 + i * 2}" fill="#1c0d38"/>`)}
    ${block(51, 130, 285, 44, '#2a1450', 0.16)}<rect y="180" width="${W}" height="200" fill="url(#ws-haze)"/>${middle}${cables}${signs}${street}${wet}`)
    + each(6, (i) => `<i class="ws-car" style="top:${10 + i * 8}%;--t:${6 + (i * 2.7) % 7}s;--d:-${i * 2.1}s;--c:${NEON[i % 3]};animation-direction:${i % 2 ? 'reverse' : 'normal'};scale:${i % 2 ? -1 : 1} 1"></i>`)
    + rain('far', 11, 150, 20, 1) + each(4, walker) + rain('mid', 23, 70, 44, 1.5) + rain('near', 37, 20, 110, 2.4)
    + each(26, (i) => `<i class="ws-splash" style="left:${(i * 41 + 3) % 100}%;bottom:${(i * 7) % 5}%;--d:-${((i * 0.37) % 1.1).toFixed(2)}s;--t:${0.8 + (i % 4) * 0.15}s"></i>`);
}

/* ---------- Clockwork ---------- */
const gearPath = (n, r, tooth) => { let d = ''; for (let i = 0; i < n; i++) { const a = (i / n) * 2 * Math.PI, s = Math.PI / n; [[r, -0.62], [r + tooth, -0.32], [r + tooth, 0.32], [r, 0.62]].forEach(([k, f], j) => { d += `${i + j ? 'L' : 'M'}${(Math.cos(a + s * f) * k).toFixed(1)} ${(Math.sin(a + s * f) * k).toFixed(1)}`; }); } return d + 'z'; };
const gear = (n, fill, dark) => `<path d="${gearPath(n, 84, 13)}" fill="${fill}"/><circle r="66" fill="${dark}"/>${each(6, (i) => `<rect x="-6" y="-70" width="12" height="62" fill="${fill}" transform="rotate(${i * 60})"/>`)}<circle r="22" fill="${fill}"/><circle r="9" fill="${dark}"/><circle r="75" fill="none" stroke="#fff" stroke-opacity=".16" stroke-width="2"/>`;
const gearBox = (cls, n, fill, style) => `<div class="ws-gear ${cls}" style="${style}">${svg(gear(n, fill, '#1a120b'), '', '-100 -100 200 200', 'xMidYMid meet')}</div>`;
const rivets = (n, x, y, dx, dy, c = '#c08a45') => each(n, (i) => `<circle cx="${x + i * dx}" cy="${y + i * dy}" r="4" fill="${c}"/>`);
function steam() {
  const dial = (i) => `<circle r="31" fill="#b57c36"/><circle r="25" fill="#f1e4c6"/>${each(9, (k) => `<path d="M0-22v6" stroke="#3a2815" stroke-width="2" transform="rotate(${-120 + k * 30})"/>`)}<g class="needle" style="--n:${-100 + (i * 67) % 190}deg"><path d="M-2.5 5L0-19 2.5 5z" fill="#a5281b"/></g><circle r="4" fill="#3a2815"/>`;
  const bulb = `<path d="M-6-18h12v-9H-6z" fill="#b57c36"/><path d="M-6-18C-16-6-15 14 0 14S16-6 6-18z" fill="#54402a"/><path class="lamp" d="M-6-18C-16-6-15 14 0 14S16-6 6-18z" fill="#ffcf7d"/><path d="M-4-14L-5 2 0-5 5 2 4-14" fill="none" stroke="#fff2d0" stroke-width="1.6"/><circle class="lamp" r="58" fill="url(#ws-lamp)"/>`;
  return svg(`<defs>${fade('ws-wall', [[0, '#1b120b'], [1, '#33231a']])}${fade('ws-pipe', [[0, '#e0aa5c'], [0.35, '#b07a38'], [1, '#553615']])}${fade('ws-pipeh', [[0, '#e0aa5c'], [0.35, '#b07a38'], [1, '#553615']], 1, 0)}${ball('ws-lamp', [[0, '#ffc97a', 0.45], [1, '#ff9d3c', 0]])}</defs>
    <rect width="${W}" height="${H}" fill="url(#ws-wall)"/>${each(9, (i) => `<rect x="${i * 200}" width="3" height="${H}" fill="#000" opacity=".35"/>${rivets(11, i * 200 + 14, 14, 0, 38, '#4d3825')}${rivets(11, i * 200 - 14, 14, 0, 38, '#4d3825')}`)}`)
    + gearBox('slow', 22, '#8a5f2c', 'left:8%;height:120%;top:-20%') + gearBox('back', 16, '#b57c36', 'left:24%;height:74%;top:34%') + gearBox('', 12, '#6f5233', 'left:36%;height:50%;top:-8%') + gearBox('slow', 20, '#b57c36', 'left:50%;height:104%;top:-6%') + gearBox('back', 14, '#8a5f2c', 'left:66%;height:66%;top:40%') + gearBox('', 18, '#6f5233', 'left:80%;height:96%;top:-24%') + gearBox('back', 12, '#b57c36', 'left:94%;height:60%;top:38%')
    + svg(`<rect y="66" width="${W}" height="24" fill="url(#ws-pipe)"/><rect y="352" width="${W}" height="34" fill="url(#ws-pipe)"/>${each(10, (i) => `<rect x="${60 + i * 164}" y="60" width="20" height="36" rx="3" fill="#8a5f2c"/><rect x="${20 + i * 164}" y="345" width="24" height="48" rx="3" fill="#8a5f2c"/>`)}${each(5, (i) => `<rect x="${150 + i * 320}" y="90" width="20" height="262" fill="url(#ws-pipeh)"/><rect x="${144 + i * 320}" y="200" width="32" height="16" rx="3" fill="#8a5f2c"/>`)}
      ${each(10, (i) => at(80 + i * 160, 306, wk((i * 170) % 390 + 5, dial(i), 'wk-dial')))}${each(19, (i) => at(40 + i * 84, 118, wk((i * 110) % 400, bulb, 'wk-lamp')))}`, 'ws-art')
    + each(4, (i) => `<i class="ws-puff" style="left:${14 + i * 24}%;--d:-${i * 1.4}s"></i>`);
}

/* ---------- Crimson manor ---------- */
const GOLD = '#cfa75a';
const damask = (c) => `<path d="M0-52C18-34 22-20 10-8 26-14 36 0 24 14 14 24 4 16 0 8-4 16-14 24-24 14-36 0-26-14-10-8-22-20-18-34 0-52zM0 14C9 24 9 38 0 50-9 38-9 24 0 14z" fill="${c}"/>`;
function velvet() {
  const candle = (h) => `<rect x="-4.5" y="${-h}" width="9" height="${h}" fill="#f2e6cf"/><path class="lamp flame" d="M0 ${-h - 24}C8 ${-h - 12} 6 ${-h - 2} 0 ${-h - 2}S-8 ${-h - 12} 0 ${-h - 24}z" fill="#ffc766"/><circle class="lamp" cy="${-h - 12}" r="56" fill="url(#ws-lamp)"/>`;
  const sitter = [`<path d="M-30 46C-30 14-14 8 0 8S30 14 30 46zM0-30a17 19 0 1 1 0 38 17 19 0 0 1 0-38zM-22-26h44v-7H-22zM-13-33h26v-26h-26z" fill="#12070a"/>`, `<path d="M-34 46C-28 12-12 12 0 10S28 12 34 46zM0-32a18 21 0 1 1 0 42 18 21 0 0 1 0-42z" fill="#12070a"/><circle cy="-38" r="13" fill="#12070a"/>`, `<path d="M-26 46C-30 10-16 0-12-10L-20-34-6-22H6L20-34 12-10C16 0 30 10 26 46z" fill="#12070a"/>`, `<path d="M-40 46L-8-6 6 12 18-2 40 46z" fill="#12070a"/><circle cx="18" cy="-22" r="10" fill="#8e2231"/>`];
  const frame = (i, w, h) => `<rect x="${-w / 2 - 12}" y="${-h / 2 - 12}" width="${w + 24}" height="${h + 24}" rx="5" fill="${GOLD}"/><rect x="${-w / 2 - 5}" y="${-h / 2 - 5}" width="${w + 10}" height="${h + 10}" fill="#7a5a26"/><rect x="${-w / 2}" y="${-h / 2}" width="${w}" height="${h}" fill="#4a1520"/><svg x="${-w / 2}" y="${-h / 2}" width="${w}" height="${h}" viewBox="-44 -66 88 112" preserveAspectRatio="xMidYMax slice">${sitter[i % 4]}</svg>${[[-1, -1], [1, -1], [-1, 1], [1, 1]].map(([a, b]) => `<circle cx="${a * (w / 2 + 6)}" cy="${b * (h / 2 + 6)}" r="9" fill="${GOLD}"/>`).join('')}`;
  const F = [[70, 190, 80, 104], [204, 176, 96, 120], [352, 200, 74, 94], [490, 182, 92, 116], [1110, 182, 92, 116], [1248, 200, 74, 94], [1396, 176, 96, 120], [1530, 190, 80, 104]];
  const drape = (x, flip) => `<g transform="translate(${x} 0) scale(${flip} 1)">${each(6, (i) => `<path d="M${i * 24} 0h26C${i * 24 + 30} 120 ${i * 13 + 18} 210 ${i * 9 + 8} 262C${i * 10 + 16} 320 ${i * 16 + 18} 370 ${i * 17 + 20} 400H${i * 17}C${i * 14} 350 ${i * 8} 300 ${i * 8} 262C${i * 10} 200 ${i * 24 + 4} 110 ${i * 24} 0z" fill="${i % 2 ? '#7c1424' : '#a51e33'}"/>`)}<path d="M-4 254h66v14H-4z" fill="${GOLD}"/><path d="M50 266l8 40h-16z" fill="${GOLD}"/></g>`;
  return svg(`<defs><pattern id="ws-paper" width="100" height="140" patternUnits="userSpaceOnUse"><rect width="100" height="140" fill="#17070b"/><g transform="translate(50 66)">${damask('#2b0c13')}</g>${[[0, -4], [100, -4], [0, 136], [100, 136]].map(([x, y]) => `<g transform="translate(${x} ${y})">${damask('#2b0c13')}</g>`).join('')}</pattern>${ball('ws-lamp', [[0, '#ffc98a', 0.4], [1, '#ff8a4a', 0]])}</defs>
    <rect width="${W}" height="${H}" fill="url(#ws-paper)"/><rect y="30" width="${W}" height="5" fill="${GOLD}" opacity=".7"/>${F.map(([x, y, w, h], i) => at(x, y, frame(i, w, h))).join('')}
    <rect y="336" width="${W}" height="10" fill="${GOLD}"/><rect y="346" width="${W}" height="60" fill="#0d0406"/>${each(16, (i) => `<rect x="${12 + i * 100}" y="358" width="76" height="60" fill="none" stroke="${GOLD}" stroke-opacity=".45" stroke-width="2"/>`)}
    ${each(26, (i) => { const x = 22 + i * 62; return Math.abs(x - 800) < 40 ? '' : at(x, 336, wk((i * 137) % 400, candle(16 + (i * 13) % 26), 'wk-lamp')); })}${drape(0, 1)}${drape(W, -1)}`)
    + `<div class="ws-lantern ws-chandelier">${svg(`<path d="M0-900V30" stroke="${GOLD}" stroke-width="3"/><path d="M-92 78C-92 128-40 124 0 112S92 128 92 78M-56 70C-56 104-26 104 0 98S56 104 56 70M0 30v96" fill="none" stroke="${GOLD}" stroke-width="5"/><circle cy="46" r="10" fill="${GOLD}"/><circle cy="128" r="8" fill="#d42f45"/>${[-92, -56, 0, 56, 92].map((x, i) => at(x, [78, 70, 62, 70, 78][i], `<path d="M-10 0h20l-4 6H-6z" fill="${GOLD}"/>${candle(20)}`)).join('')}${each(9, (i) => `<path d="M${-80 + i * 20} ${116 + (i % 2) * 4}v8l3 6-3 6-3-6 3-6" fill="#f7d7d2" opacity=".8"/>`)}`, 'ws-hang', '-120 0 240 150', 'xMidYMax meet')}</div><i class="ws-flicker"></i>`;
}

/* ---------- Deep sea ---------- */
function sea() {
  const r = dice(19), GLOW = ['#4df0e0', '#ff8fc7', '#ffd27a', '#8fa8ff'];
  const kelp = (x, h, w, c) => { let d = `M${x} 410`, l = ''; for (let y = 0; y < h; y += 36) { const k = (y / 36) % 2 ? 1 : -1; d += `q${k * w} -18 0 -36`; l += `<path d="M${x} ${400 - y}q${k * 30} -4 ${k * 40} -26q${-k * 30} 0 ${-k * 40} 26z" fill="${c}"/>`; } return `<path d="${d}" fill="none" stroke="${c}" stroke-width="5"/>${l}`; };
  const anemone = (c, i) => `<circle class="lamp" cy="-20" r="52" fill="url(#ws-g${i})"/>${each(9, (k) => { const a = (k - 4) * 0.28, l = 30 + (k % 3) * 8; return `<path d="M${(k - 4) * 3} 0Q${(Math.sin(a) * l * 0.4).toFixed(0)} ${-l * 0.7} ${(Math.sin(a) * l * 1.2).toFixed(0)} ${(-Math.cos(a) * l).toFixed(0)}" fill="none" stroke="${c}" stroke-width="5" stroke-linecap="round"/>`; })}`;
  const coral = (c, i) => `<circle class="lamp" cy="-26" r="52" fill="url(#ws-g${i})"/><path d="M0 4V-26M0-12L-20-30V-46M-20-30L-32-40M0-20L18-36V-54M18-36L30-42M0-26L-5-58" fill="none" stroke="${c}" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>`;
  const fish = (c) => `<path d="M0 0C14-13 38-13 52 0 38 13 14 13 0 0L-14-11V11z" fill="${c}"/><circle cx="40" cy="-2" r="2.4" fill="#04121f"/>`;
  const jelly = (c) => svg(`<defs>${ball('ws-j' + c.slice(1), [[0, c, 0.5], [1, c, 0]])}</defs><circle cy="-8" r="70" fill="url(#ws-j${c.slice(1)})"/>${each(5, (k) => `<path d="M${-20 + k * 10} 6q${k % 2 ? 9 : -9} 18 0 34t0 ${22 + (k % 3) * 8}" fill="none" stroke="${c}" stroke-opacity=".7" stroke-width="3" stroke-linecap="round"/>`)}<path d="M-32 8C-34-40 34-40 32 8q-8 7-16 0-8 7-16 0-8 7-16 0-8 7-16 0z" fill="${c}" fill-opacity=".75"/><path d="M-20-8q5-16 18-18" fill="none" stroke="#fff" stroke-opacity=".7" stroke-width="3" stroke-linecap="round"/>`, '', '-70 -80 140 160', 'xMidYMid meet');
  return svg(`<defs>${fade('ws-sky', [[0, '#1a7f96'], [0.35, '#0e4f74'], [0.75, '#082a4c'], [1, '#061a33']])}${GLOW.map((c, i) => ball(`ws-g${i}`, [[0, c, 0.42], [1, c, 0]])).join('')}</defs><rect width="${W}" height="${H}" fill="url(#ws-sky)"/>
    ${ridge(33, 350, 120, 230, '#0a3557')}${ridge(8, 375, 80, 160, '#072744')}`)
    + each(5, (i) => `<i class="ws-ray" style="left:${6 + i * 20}%;--t:${7 + i * 1.6}s;--d:-${i * 2.3}s"></i>`)
    + each(3, (i) => `<div class="ws-school" style="top:${[22, 46, 12][i]}%;--t:${[38, 52, 64][i]}s;--d:-${[6, 30, 44][i]}s;animation-direction:${i === 1 ? 'reverse' : 'normal'};scale:${i === 1 ? -1 : 1} 1">${svg(each(9, (k) => at(30 + (k % 3) * 74 + (k % 2) * 22, 24 + Math.floor(k / 3) * 30 + (k % 3) * 8, fish(['#ffb45e', '#9fe3ef', '#f4779b'][i]), 0.62)), '', '0 0 260 120', 'xMidYMid meet')}</div>`)
    + svg(`${each(26, (i) => { const x = i < 13 ? i * 44 : 1060 + (i - 13) * 44; return kelp(x, 90 + r() * 190 * Math.abs((i % 13) - 6) / 6 + 30, 10, ['#0c4b4a', '#116057', '#0a3c45'][i % 3]); })}<path d="M0 ${H}V368Q200 340 420 366T830 372 1220 360T${W} 366V${H}z" fill="#051428"/>
      ${each(20, (i) => at(40 + i * 80, 374 + (i % 3) * 6, wk((i * 150) % 400, (i % 2 ? anemone : coral)(GLOW[i % 4], i % 4), 'wk-lamp'), 0.9 + (i % 3) * 0.15))}`)
    + [['#ff9fd2', 17, 10, 46], ['#8fd8ff', 71, 26, 38], ['#c9a4ff', 45, 4, 30], ['#8ff5dc', 88, 8, 32]].map(([c, x, y, h], i) => `<div class="ws-jelly" style="left:${x}%;top:${y}%;height:${h}%;--t:${6 + i * 1.3}s;--d:-${i * 2}s">${jelly(c)}</div>`).join('')
    + each(12, (i) => `<i class="ws-bubble" style="left:${(i * 31 + 7) % 98}%;--s:${0.6 + (i % 4) * 0.35}vh;--t:${6 + (i % 5) * 1.6}s;--d:-${(i * 1.7).toFixed(1)}s"></i>`);
}

/* ---------- Moon castle ---------- */
const cloud = (c, o = 1) => `<path d="M10 60h380a18 18 0 0 0 0-36H300a16 16 0 0 0-16-20H170a20 20 0 0 0-20 20H80a18 18 0 0 0-18 18H10a9 9 0 0 0 0 18z" fill="${c}" opacity="${o}"/>`;
function moon() {
  const r = dice(29);
  const roof = (w, y, h) => `<path d="M${-w * 0.62} ${y}Q${-w * 0.42} ${y - h * 0.25} ${-w * 0.34} ${y - h}H${w * 0.34}Q${w * 0.42} ${y - h * 0.25} ${w * 0.62} ${y}Q${w * 0.5} ${y + 5} ${w * 0.44} ${y + 5}H${-w * 0.44}Q${-w * 0.5} ${y + 5} ${-w * 0.62} ${y}z" fill="#141a38"/>`;
  let floors = '', y = 0;
  [[230, 46], [190, 42], [150, 38], [112, 36], [78, 34]].forEach(([w, h], f) => {
    const n = 7 - f;
    floors += `<rect x="${-w / 2}" y="${y - h}" width="${w}" height="${h}" fill="#d9d4e4"/><rect x="${-w / 2}" y="${y - h * 0.36}" width="${w}" height="${h * 0.36}" fill="#2a2f56"/>${each(n, (i) => at((-w / 2 + (i + 0.5) * (w / n)).toFixed(1), y - h * 0.46, wk(f * 80 + i * 9, `<rect x="-5" y="-14" width="10" height="14" fill="#3b3f63"/><rect class="lamp" x="-5" y="-14" width="10" height="14" fill="#ffc861"/>`, 'wk-lamp')))}${roof(w, y - h, 24)}`;
    if (f === 1 || f === 3) floors += `<path d="M${-w * 0.2} ${y - h - 4}L0 ${y - h - 32} ${w * 0.2} ${y - h - 4}z" fill="#1c2348" stroke="#cda755" stroke-width="2"/>`;
    y -= h + 20;
  });
  floors += `<path d="M-30 ${y - 2}q-10-6-8-18 8 6 14 14M30 ${y - 2}q10-6 8-18-8 6-14 14" fill="#e3bd62"/>`;
  const lantern = `<path d="M0-40v16" stroke="#141a38" stroke-width="2"/><rect x="-9" y="-26" width="18" height="26" rx="7" fill="#6b4a4a"/><rect class="lamp" x="-9" y="-26" width="18" height="26" rx="7" fill="#ffb25c"/><circle class="lamp" cy="-13" r="40" fill="url(#ws-lamp)"/>`;
  const pine = (s) => `<path d="M-4 0Q6-50-8-92" fill="none" stroke="#0a0e22" stroke-width="10"/>${[[-30, -60, 44], [26, -76, 42], [-14, -104, 48], [14, -38, 30]].map(([x, yy, w]) => `<ellipse cx="${x}" cy="${yy}" rx="${w}" ry="13" fill="${s}"/>`).join('')}`;
  return svg(`<defs>${fade('ws-sky', [[0, '#0a0f2b'], [0.6, '#252b63'], [1, '#5b5591']])}${ball('ws-moon', [[0, '#fff0c9', 0.6], [0.6, '#ffe2a6', 0.16], [1, '#ffe2a6', 0]])}${ball('ws-lamp', [[0, '#ffb861', 0.45], [1, '#ff9d3c', 0]])}</defs><rect width="${W}" height="${H}" fill="url(#ws-sky)"/>${stars(150, 37, 300)}
    <circle cx="800" cy="196" r="320" fill="url(#ws-moon)"/><circle cx="800" cy="196" r="172" fill="#fbe9bd"/>${[[720, 130, 26], [870, 110, 16], [900, 230, 34], [690, 240, 18], [780, 280, 22]].map(([x, yy, q]) => `<circle cx="${x}" cy="${yy}" r="${q}" fill="#ecd29a" opacity=".7"/>`).join('')}`)
    + `<div class="ws-strip drift">${each(2, () => svg(each(5, (i) => at(40 + i * 305, 60 + (i * 97) % 190, cloud('#8d8bc4', 0.35), 0.6 + (i % 3) * 0.15)), '', `0 0 ${W} ${H}`, 'none'))}</div>`
    + svg(`${ridge(41, 350, 110, 220, '#1b2150')}<path d="M560 400L640 322H960L1040 400z" fill="#3a3f6e"/>${each(5, (k) => each(13 - k, (i) => `<rect x="${(648 - k * 18 + i * (304 + k * 36) / (13 - k)).toFixed(0)}" y="${326 + k * 15}" width="${((304 + k * 36) / (13 - k) - 4).toFixed(0)}" height="11" rx="3" fill="#4a5086"/>`))}${at(800, 326, floors, 0.8)}
      ${each(8, (i) => at(i < 4 ? 50 + i * 140 : 1130 + (i - 4) * 140, 384, pine(i % 2 ? '#0f1634' : '#141d40'), 0.9 + r() * 0.6))}<rect y="380" width="${W}" height="30" fill="#0b1026"/><path d="M0 300Q290 356 566 306M1034 306Q1310 356 ${W} 300" fill="none" stroke="#141a38" stroke-width="3"/>
      ${each(16, (i) => { const k = i % 8, t = (k + 0.5) / 8, yy = 300 + Math.sin(Math.PI * t) * 27; return at(Math.round(i < 8 ? t * 566 : 1034 + t * 566), Math.round(yy + 38), wk(k * 45 + (i < 8 ? 0 : 6), lantern, 'wk-lamp')); })}`)
    + `<div class="ws-strip drift fast">${each(2, () => svg(each(4, (i) => at(20 + i * 400, 296 + (i % 2) * 40, cloud('#d9b866', 0.8), 0.62)), '', `0 0 ${W} ${H}`, 'none'))}</div>`;
}

/* ---------- Snowed-in inn ---------- */
function snow() {
  const r = dice(43);
  const fir = (h) => `<path d="M0 0v${-h}" stroke="#1d2a3c" stroke-width="8"/>${each(5, (i) => { const y = -h * (0.14 + i * 0.18), s = (1 - i * 0.16) * h * 0.34; return `<path d="M0 ${y - s}L${s} ${y}H${-s}z" fill="#1c3040"/><path d="M0 ${y - s}L${s * 0.8} ${y - s * 0.2}Q${s * 0.3} ${y - s * 0.34} 0 ${y - s * 0.28}T${-s * 0.8} ${y - s * 0.2}z" fill="#e8f0fa"/>`; })}`;
  const hut = (w) => `<rect x="${-w / 2}" y="-36" width="${w}" height="36" fill="#2b2530"/>${each(3, (i) => `<rect x="${-w / 2 + 10 + i * (w - 20) / 3}" y="-27" width="${(w - 20) / 3 - 6}" height="18" fill="#ffc46c"/>`)}<path d="M${-w * 0.66} -32L0 ${-38 - w * 0.5} ${w * 0.66} -32z" fill="#eaf1fa"/><path d="M${-w * 0.66} -32L${-w * 0.5} -28H${w * 0.5}L${w * 0.66} -32z" fill="#a9b9d0"/>`;
  const lamp = `<path d="M0-60V-18" stroke="#3a2417" stroke-width="3"/><path d="M-26 22H26L20-20H-20z" fill="#7b6852"/><path class="lamp" d="M-26 22H26L20-20H-20z" fill="#ffdf9f"/><path d="M-26 22H26M-20-20H20M-8-20L-10 22M8-20L10 22M-23 2H23" stroke="#4a2d1b" stroke-width="3" fill="none"/><circle class="lamp" r="90" fill="url(#ws-lamp)"/>`;
  const POTS = [(c) => `<path d="M-9 0h18q5-16-2-24l-3-8v-8h-8v8l-3 8q-7 8-2 24z" fill="${c}"/>`, (c) => `<path d="M-14-18h28l-4 18h-20z" fill="${c}"/><path d="M-14-18h28" stroke="#fff" stroke-opacity=".4" stroke-width="3"/>`, (c) => `<ellipse cy="-13" rx="19" ry="13" fill="${c}"/><path d="M17-17l12-9M-12-24a13 11 0 0 1 24 0" fill="none" stroke="${c}" stroke-width="5"/><circle cy="-27" r="4" fill="${c}"/>`, (c) => `<ellipse cy="-8" rx="17" ry="8" fill="${c}"/><circle cy="-22" r="11" fill="#f08a3c"/><path d="M0-32q8-6 12 0-6 5-12 0z" fill="#4f7a3c"/>`];
  const open = [40, 560, 1080].map((x) => `M${x} 56h480v288h-480z`).join('');
  return `<div class="ws-out">${svg(`<defs>${fade('ws-sky', [[0, '#1b2a48'], [0.6, '#46608a'], [1, '#8ea4c4']])}</defs><rect width="${W}" height="${H}" fill="url(#ws-sky)"/>${ridge(15, 290, 130, 260, '#7288ac')}${ridge(27, 312, 70, 190, '#9fb2cf')}<path d="M0 ${H}V306Q260 280 520 304T1060 300 ${W} 296V${H}z" fill="#dbe6f4"/>
      ${each(12, (i) => at(70 + i * 134, 312 + r() * 16, fir(90 + r() * 90)))}${at(330, 326, hut(120))}${at(880, 330, hut(150))}${at(1370, 324, hut(110))}<path d="M0 ${H}V330Q300 312 640 332T1240 326 ${W} 334V${H}z" fill="#f2f7fd"/>`)}<i class="ws-snow a"></i><i class="ws-snow b"></i><i class="ws-snow c"></i></div>`
    + svg(`<defs>${ball('ws-lamp', [[0, '#ffd38a', 0.45], [1, '#ffb45c', 0]])}${fade('ws-wall', [[0, '#4c2e1c'], [1, '#6d4327']])}</defs><path fill="url(#ws-wall)" fill-rule="evenodd" d="M0 0h${W}v${H}H0z${open}"/>
      ${[40, 560, 1080].map((x) => `<path d="M${x} 56h480v288h-480z" fill="none" stroke="#2c190e" stroke-width="8"/><path d="M${x + 240} 56v288" stroke="#2c190e" stroke-width="6"/>${[0, 400].map((k) => `<rect x="${x + k}" y="56" width="80" height="288" fill="#f6e3bd" fill-opacity=".92"/><path d="M${x + k + 40} 56v288${each(5, (n) => `M${x + k} ${104 + n * 48}h80`)}M${x + k} 56h80v288h-80z" stroke="#5b3820" stroke-width="3.5" fill="none"/>`).join('')}<path d="M${x + 80} 344v-7q60-9 120 0t120 0 80 1v6z" fill="#f2f7fd"/>`).join('')}
      <rect y="344" width="${W}" height="14" fill="#8d5a35"/><rect y="358" width="${W}" height="50" fill="#3b2214"/>
      ${each(26, (i) => at(34 + i * 61, 350, wk((i * 37) % 290, POTS[i % 4](['#3f5f86', '#d9cbb0', '#54433a', '#a5472f', '#e7dcc4'][(i * 3) % 5]), 'wk-drop'), 1.05))}${each(9, (i) => at(40 + i * 190, 104, wk(300 + i * 11, lamp, 'wk-lamp')))}`);
}

const SCENES = { dark: storehouse, shrine, train, sea, moon, snow, neon, steam, velvet };
const drawn = {};
/** What's behind the gate. */
export const scene = (world) => (drawn[world] ??= SCENES[world]());

/* ---------- the gates ---------- */
const pair = (body) => `<div class="wg-l">${body(0)}</div><div class="wg-r">${body(1)}</div>`;
const GATES = {
  dark: () => pair((i) => `<b>${'秘蔵'[i]}</b><i></i>`),
  // Three torii on the way up the hill. Opening walks through them.
  shrine: () => `<div class="wg-sky">${svg(`<defs>${fade('wg-sky', [[0, '#080b20'], [0.6, '#1f1d48'], [1, '#5a315f']])}${ball('wg-moon', [[0, '#fff3d6', 0.6], [0.45, '#f7c9c0', 0.14], [1, '#f7c9c0', 0]])}</defs><rect width="1600" height="900" fill="url(#wg-sky)"/><g transform="scale(1 2.1)">${stars(170, 61, 300)}</g><circle cx="800" cy="430" r="330" fill="url(#wg-moon)"/><circle cx="800" cy="430" r="105" fill="#fdeed0"/><g transform="translate(0 500)">${ridge(13, 250, 130, 200, '#1a1a3c')}</g><path d="M300 900L730 640h140L1300 900z" fill="#262747"/>${each(8, (i) => `<rect x="${700 - i * i * 6 - i * 10}" y="${650 + i * i * 4 + i * 4}" width="${200 + i * i * 12 + i * 20}" height="${3 + i}" fill="#3d406a"/>`)}`, '', '0 0 1600 900', 'xMidYMid slice')}</div>
    ${[3, 2, 1].map((n) => `<div class="wg-torii t${n}">${svg(`<g transform="translate(800 900)">${torii([0, 1500, 900, 520][n], [0, 830, 560, 350][n], [0, 92, 54, 30][n])}</g>`, '', '0 0 1600 900', 'xMidYMax slice')}</div>`).join('')}<div class="wg-plaque"><b>秘蔵</b></div>`,
  train: () => pair((i) => `<span class="wg-window"><i></i></span><span class="wg-notice"><b>${'秘蔵'[i]}</b></span><span class="wg-grip"></span>`),
  // A round hatch in a steel wall: the wheel turns, the hatch swings aside and you swim through.
  sea: () => `<div class="wg-hull">${svg(`<defs>${fade('wg-steel', [[0, '#3a5661'], [0.5, '#253c47'], [1, '#14262f']])}</defs><path fill="url(#wg-steel)" fill-rule="evenodd" d="M0 0h1600v900H0zM800 120a330 330 0 1 0 .1 0z"/><path d="M0 170h480M1120 170h480M0 730h480M1120 730h480M250 0v900M1350 0v900" stroke="#0c1920" stroke-width="5" fill="none"/>${rivets(18, 24, 190, 26, 0, '#6d8b95')}${rivets(18, 1134, 190, 26, 0, '#6d8b95')}${rivets(18, 24, 710, 26, 0, '#6d8b95')}${rivets(18, 1134, 710, 26, 0, '#6d8b95')}<circle cx="800" cy="450" r="352" fill="none" stroke="#b98d4b" stroke-width="44"/><circle cx="800" cy="450" r="374" fill="none" stroke="#7a5a2c" stroke-width="4"/>${each(24, (i) => `<circle cx="${(800 + Math.cos(i * Math.PI / 12) * 352).toFixed(0)}" cy="${(450 + Math.sin(i * Math.PI / 12) * 352).toFixed(0)}" r="9" fill="#f0cd8d"/>`)}`, '', '0 0 1600 900', 'xMidYMid slice')}<b>秘</b><b>蔵</b></div>
    <div class="wg-hatch">${svg(`<circle r="334" fill="#20363f"/><circle r="322" fill="#2f4b56"/><circle r="250" fill="#263f49" stroke="#14262f" stroke-width="6"/>${each(16, (i) => `<circle cx="${(Math.cos(i * Math.PI / 8) * 287).toFixed(0)}" cy="${(Math.sin(i * Math.PI / 8) * 287).toFixed(0)}" r="11" fill="#7d9ba5"/>`)}`, '', '-335 -335 670 670', 'xMidYMid meet')}<div class="wg-wheel">${svg(`<circle r="150" fill="none" stroke="#c8473a" stroke-width="30"/>${each(3, (i) => `<rect x="-150" y="-12" width="300" height="24" fill="#c8473a" transform="rotate(${i * 60})"/>`)}<circle r="42" fill="#e2695b"/><circle r="18" fill="#7c231b"/><circle r="158" fill="none" stroke="#fff" stroke-opacity=".2" stroke-width="4"/>`, '', '-170 -170 340 340', 'xMidYMid meet')}</div></div>`,
  // Three pairs of painted screens, one behind the other.
  moon: () => [3, 2, 1].map((n) => `<div class="wg-screen s${n}">${pair((i) => svg(`<defs>${fade(`wg-gold${n}${i}`, n === 1 ? [[0, '#d8b25c'], [1, '#a97f33']] : n === 2 ? [[0, '#2c3470'], [1, '#141a42']] : [[0, '#e9e2d0'], [1, '#c8bda4']])}</defs><rect width="800" height="900" fill="url(#wg-gold${n}${i})"/>${n === 1 ? each(5, (k) => at(-60 + (k * 230) % 640, [60, 190, 610, 730, 800][k], cloud('#f0d492', 0.75), 0.9 + (k % 3) * 0.25)) + (i ? ridge(6, 330, 120, 220, '#6d5626').replace('<path', '<path transform="translate(-200 490)"') : `<g transform="translate(-100 490)">${ridge(12, 330, 120, 220, '#6d5626')}</g>`)
      : n === 2 ? `<circle cx="${i ? 0 : 800}" cy="400" r="240" fill="#fbe9bd"/>${each(4, (k) => at(-40 + k * 190, 560 + (k % 2) * 110, cloud('#5c64ad', 0.7)))}` : each(5, (k) => `<path d="M${160 * k} 0v900M0 ${180 * k}h800" stroke="#6a4a30" stroke-width="7"/>`)}<rect x="9" y="9" width="782" height="882" fill="none" stroke="#171026" stroke-width="18"/>`, '', '0 0 800 900', 'none') + (n === 1 ? `<b>${'秘蔵'[i]}</b><i></i>` : ''))}</div>`).join(''),
  // Cloth over the way in, pushed aside.
  snow: () => `<div class="wg-rail"></div>${each(4, (i) => `<div class="wg-cloth c${i}">${i === 1 || i === 2 ? `<b>${'秘蔵'[i - 1]}</b>` : '<em></em>'}</div>`)}`,
  neon: () => `<div class="wg-top"><div class="wg-scan"></div><div class="wg-name"><b>秘蔵</b></div><span class="wg-tape"></span></div><div class="wg-bottom"><div class="wg-scan"></div><div class="wg-name"><b>秘蔵</b></div><span class="wg-tape"></span></div><div class="wg-lock"><i></i></div>`,
  steam: () => pair(() => `<span class="wg-plate"></span><span class="wg-bolts"></span>`) + `<div class="wg-cogs">${[['a', 24, '#8a5f2c'], ['b', 16, '#6f5233'], ['c', 16, '#6f5233']].map(([c, n, f]) => `<div class="cog ${c}">${svg(gear(n, f, '#1a120b'), '', '-100 -100 200 200', 'xMidYMid meet')}</div>`).join('')}</div><div class="wg-seal l"><div>${'<b>秘</b>'}</div></div><div class="wg-seal r"><div>${'<b>蔵</b>'}</div></div>`,
  velvet: () => pair((i) => svg(`<defs><pattern id="wg-dm${i}" width="100" height="140" patternUnits="userSpaceOnUse"><g transform="translate(50 66)">${damask('#2a0b12')}</g></pattern></defs><rect width="800" height="900" fill="#12060a"/><rect width="800" height="900" fill="url(#wg-dm${i})"/>
      <rect x="30" y="30" width="740" height="840" fill="none" stroke="${GOLD}" stroke-width="7"/><rect x="46" y="46" width="708" height="808" fill="none" stroke="${GOLD}" stroke-width="2"/>${[[46, 46], [754, 46], [46, 854], [754, 854]].map(([x, y]) => `<circle cx="${x}" cy="${y}" r="13" fill="${GOLD}"/>`).join('')}
      <path d="M130 470V300C130 160 270 130 400 72 530 130 670 160 670 300V470z" fill="#8e1526" stroke="${GOLD}" stroke-width="7"/><path d="M235 152V470M565 152V470M400 72V470M130 372H670" stroke="#12060a" stroke-width="7" fill="none"/><path d="M235 160V368H134V300C134 220 180 184 235 160zM565 160V368H666V300C666 220 620 184 565 160z" fill="#5f0d1a"/><circle cx="400" cy="290" r="112" fill="#c8253b" stroke="#12060a" stroke-width="9"/><circle cx="400" cy="290" r="96" fill="none" stroke="${GOLD}" stroke-width="3"/><g transform="translate(400 292) scale(1.45)">${damask(GOLD)}</g>
      <rect x="130" y="520" width="540" height="300" fill="#1a080d" stroke="${GOLD}" stroke-width="4"/><rect x="146" y="536" width="508" height="268" fill="none" stroke="${GOLD}" stroke-opacity=".5" stroke-width="2"/>`, '', '0 0 800 900', 'none') + `<b>${'秘蔵'[i]}</b><i></i>`),
};
export const gate = (world) => GATES[world]();
