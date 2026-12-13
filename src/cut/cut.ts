// The sums behind cutting a video (Cutter.tsx). All times are whole microseconds, as in src-tauri/src/cut.rs.

/** A place where the video can be cut: a video can begin there, go on there after another piece, or end. */
export type Point = { at: number; start: boolean; more: boolean; end: boolean };
export type Look = { dur: number; turns: boolean; w: number; h: number; turn: number; sounds: number; subs: number; points: Point[]; secret: boolean; /** It can't be cut as it is, only made again. */ again: boolean };
export type Part = { file: number; from: number; to: number | null };

/** 1:02.3 */
export const exact = (us: number, /** With hundredths. */ fine = false) => {
  const k = fine ? 100 : 10, t = Math.max(0, Math.round((us * k) / 1e6)), s = Math.floor(t / k), h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60, pad = (n: number) => String(n).padStart(2, '0');
  return `${h ? `${h}:${pad(m)}` : m}:${pad(s % 60)}.${String(t % k).padStart(fine ? 2 : 1, '0')}`;
};

/** What stays, in order. */
export function partsOf(file: number, { first, dur, a, b, out }: { first: number; dur: number; a: number; b: number; out: boolean }): Part[] {
  const part = (from: number, to: number): Part => ({ file, from: Math.round(from), to: to >= dur ? null : Math.round(to) });
  if (!out) return b > a ? [part(a, b)] : [];
  return [...(a > first ? [part(first, a)] : []), ...(b < dur ? [part(b, dur)] : [])];
}

type Ask = (from: number, to: number) => Promise<Point[]>;
type Move = { hand: 'a' | 'b'; at: number; /** To the nearest place, or the next one that way. */ way: -1 | 0 | 1; out: boolean; dur: number; first: number; a: number; b: number };

/** The nearest place where a handle can be. The beginning and the end always are one. */
export async function settle(ask: Ask, { hand, at, way, out, dur, first, a, b }: Move): Promise<number> {
  /** A piece begins at this handle, or else one ends there. */
  const begins = (hand === 'a') !== out;
  const low = hand === 'a' ? first : a + 1, high = hand === 'b' ? dur : b - 1;
  // What comes after a cut in the middle has to fit onto what's before it. Alone, it only has to begin well.
  const second = out && hand === 'b' && a > first;
  const fits = (p: Point) => (begins ? (second ? p.more : p.start) : p.end) && p.at >= low && p.at <= high && !(hand === 'b' && p.at > dur - 50_000) && (way === 0 || (way < 0 ? p.at < at - 500 : p.at > at + 500));
  const edge = hand === 'a' ? first : dur, edgeFits = way === 0 || (way < 0 ? edge < at - 500 : edge > at + 500);
  let best = NaN;
  const better = (x: number) => { if (!(Math.abs(x - at) >= Math.abs(best - at))) best = x; };
  // Usually one look is enough. Some videos have few places, and then it looks further away.
  for (const wide of [0, 10e6, 55e6]) {
    for (const p of await ask(at - wide, at + wide)) if (fits(p)) better(p.at);
    if (!Number.isNaN(best) && Math.abs(best - at) <= Math.max(wide, 3e6)) break;
  }
  if (edgeFits) better(edge);
  return Number.isNaN(best) ? (way ? at : edge) : best;
}
