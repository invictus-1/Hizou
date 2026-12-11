// Where everything in the grid, the flow and the list goes. Worked out for the whole list at once, so
// Browse can ask what's on screen at any height without drawing the rest.
import type { Entry } from './model';

export type Mode = 'grid' | 'flow' | 'list';
export const GAP = 16;
const CAPTION = 46, LINE = 44, NEAR = 10;
/** The room between things, beside them, and for their names. The phone has less of all of it. */
export type Room = { gap: number; near: number; caption: number };
const ROOMY: Room = { gap: GAP, near: NEAR, caption: CAPTION };

export type Plan = {
  rows: number; height: number;
  /** The first thing in a row, and the row something is in. `first(rows)` is the end of the list. */
  first: (r: number) => number; rowOf: (i: number) => number;
  /** Where a row starts, how much height it takes, and how high its pictures are. */
  top: (r: number) => number; tall: (r: number) => number; pic: (r: number) => number;
  /** Left edge and width of everything in a row. */
  cells: (r: number) => Array<[number, number]>;
};

/** Width / height. Very long or very wide pictures are cropped a little, so they can't take over. */
function shape(e: Entry, least: number) {
  const r = e.row ?? e.folder.cover;
  const s = e.folder ? 4 / 3 : r && r.w > 0 && r.h > 0 ? r.w / r.h : r?.video ? 16 / 9 : 3 / 4;
  return Math.min(3.2, Math.max(least, s));
}

function even(n: number, cols: number, w: number, pic: number, tall: number, head: number, left: number, gap = GAP): Plan {
  const rows = Math.ceil(n / cols);
  return {
    rows, height: rows * tall + head, first: (r) => Math.min(n, r * cols), rowOf: (i) => Math.floor(i / cols), top: (r) => head + r * tall, tall: () => tall, pic: () => pic,
    cells: (r) => Array.from({ length: Math.min(n, (r + 1) * cols) - r * cols }, (_, c) => [left + c * (w + gap), w]),
  };
}

/** Every picture keeps its shape, and each row is made just high enough to reach both edges. */
function flow(list: Entry[], inner: number, size: number, { gap, near, caption }: Room): Plan {
  const least = Math.max(0.45, 84 / size), starts = [0], tops = [gap], pics: number[] = [];
  // Looked up once: a picture's size can become known while this is on screen.
  const shapes = list.map((e) => shape(e, least));
  const high = (sum: number, n: number) => (inner - near * (n - 1)) / sum;
  const end = (at: number, h: number) => { pics.push(Math.round(h)); starts.push(at); tops.push(tops[tops.length - 1] + Math.round(h) + caption + near); };
  let sum = 0, from = 0;
  for (let i = 0; i < list.length; i++) {
    const s = shapes[i], n = i - from, h = high(sum + s, n + 1);
    if (h > size) { sum += s; continue; }
    // Full with this one. It stays if that's closer to the size asked for than leaving it for the next row.
    if (n && high(sum, n) / size < size / h) { end(i, high(sum, n)); from = i; sum = s; if (high(s, 1) <= size) { end(i + 1, high(s, 1)); from = i + 1; sum = 0; } }
    else { end(i + 1, h); from = i + 1; sum = 0; }
  }
  if (from < list.length) end(list.length, size); // what's left over isn't stretched
  const find = (of: number[], v: number) => { let a = 0, b = of.length - 1; while (a < b) { const m = (a + b + 1) >> 1; if (of[m] <= v) a = m; else b = m - 1; } return a; };
  return {
    rows: pics.length, height: tops[pics.length], first: (r) => starts[r], rowOf: (i) => Math.min(pics.length - 1, find(starts, i)), top: (r) => tops[r], tall: (r) => tops[r + 1] - tops[r], pic: (r) => pics[r],
    cells: (r) => {
      const row = shapes.slice(starts[r], starts[r + 1]), full = r < pics.length - 1 || high(row.reduce((a, b) => a + b, 0), row.length) <= size;
      const h = full ? high(row.reduce((a, b) => a + b, 0), row.length) : pics[r];
      let x = gap;
      return row.map((s) => { const a = Math.round(x), b = Math.round(x + s * h); x += s * h + near; return [a, b - a]; });
    },
  };
}

export function plan(list: Entry[], mode: Mode, width: number, size: number, upright: boolean, room = ROOMY): Plan {
  const { gap, caption } = room, inner = Math.max(1, width - gap * 2);
  if (mode === 'list') return even(list.length, 1, inner, 0, LINE, 0, 0);
  if (mode === 'flow') return flow(list, inner, Math.min(size, inner), room);
  const cols = Math.max(1, Math.floor((inner + gap) / (size + gap))), w = Math.floor((inner - gap * (cols - 1)) / cols), pic = Math.round(w * (upright ? 4 / 3 : 9 / 16));
  return even(list.length, cols, w, pic, pic + caption + gap, gap, gap, gap);
}

/** The row at a height. */
export function rowAt(p: Plan, y: number) {
  let a = 0, b = Math.max(0, p.rows - 1);
  while (a < b) { const m = (a + b + 1) >> 1; if (p.top(m) <= y) a = m; else b = m - 1; }
  return a;
}

/** What's straight above or below something, `by` rows away. Past either end is the first or the last. */
export function above(p: Plan, i: number, by: number, n: number) {
  const r = p.rowOf(i), to = r + by;
  if (to < 0) return 0;
  if (to >= p.rows) return n - 1;
  const [x, w] = p.cells(r)[i - p.first(r)], mid = x + w / 2, off = p.cells(to).map(([a, b]) => Math.abs(a + b / 2 - mid));
  return p.first(to) + off.indexOf(Math.min(...off));
}
