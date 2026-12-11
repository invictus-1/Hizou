// From Gazou (src/marks.ts), the suite's picture viewer. Keep the two alike. Hizou adds the brush
// eraser ('rub'): it paints the photo itself back over everything drawn before it.
// Markup: drawing over the image. Marks are kept in the coordinates of the original image
// (its natural pixels, already turned upright by the browser), so rotating, flipping and cropping
// afterwards carry them along. The screen (SVG) and the saved file (canvas) draw them from the
// same path data, so what you see is what is saved.
import type { Edits } from './edit';

export type Pt = [number, number];
/** Where the picture is on the screen, in the editor's own pixels. */
export type ImageRect = { left: number; top: number; width: number; height: number };
export type Tool = 'pen' | 'highlight' | 'arrow' | 'rect' | 'ellipse' | 'text' | 'blur' | 'erase' | 'rub';
export type Mark =
  | { id: number; kind: 'pen' | 'highlight'; color: string; size: number; pts: Pt[] }
  | { id: number; kind: 'rub'; size: number; pts: Pt[] }
  | { id: number; kind: 'arrow' | 'rect' | 'ellipse'; color: string; size: number; a: Pt; b: Pt }
  | { id: number; kind: 'blur'; size: number; a: Pt; b: Pt }
  | { id: number; kind: 'text'; color: string; size: number; at: Pt; text: string };

export const COLORS = ['#ff3b30', '#ff9500', '#ffd60a', '#34c759', '#0a84ff', '#bf5af2', '#ffffff', '#111111'];
export const TEXT_FONT = '600 {size}px "IBM Plex Sans", "Segoe UI", sans-serif';

/** A size step (S, M, L) in the image's own pixels, so marks look the same on any photo. */
export function markSize(tool: Tool, step: 0 | 1 | 2, imgW: number, imgH: number) {
  const u = Math.max(2, Math.max(imgW, imgH) / 300);
  const k = [0.5, 1, 2][step];
  if (tool === 'text') return Math.round(u * [5, 8, 13][step]);
  if (tool === 'highlight') return u * 4 * k;
  if (tool === 'rub') return u * [4, 8, 16][step];
  if (tool === 'blur') return u * 3 * (step + 1);
  return u * k;
}

/** Maps original-image pixels to the edited image's pixels (rotation, flips, crop). No scaling. */
export function geometryMatrix(w: number, h: number, e: Edits, withCrop: boolean): { m: DOMMatrix; w: number; h: number } {
  const turns = ((e.turns % 4) + 4) % 4;
  const rw = turns % 2 ? h : w, rh = turns % 2 ? w : h;
  let m = new DOMMatrix();
  let fw = rw, fh = rh;
  if (withCrop && e.crop) {
    // The same rounding as renderGeometry in edit.ts.
    m = m.translate(-Math.round(e.crop.x * rw), -Math.round(e.crop.y * rh));
    fw = Math.max(1, Math.round(e.crop.w * rw)); fh = Math.max(1, Math.round(e.crop.h * rh));
  }
  m = m.translate(rw / 2, rh / 2).scale(e.flipH ? -1 : 1, e.flipV ? -1 : 1).rotate(turns * 90).translate(-w / 2, -h / 2);
  return { m, w: fw, h: fh };
}

const f = (n: number) => Math.round(n * 100) / 100;

/** The arrow's shaft (ending at the head's base) and head, for a line from a to b. */
function arrowParts(a: Pt, b: Pt, size: number) {
  const dx = b[0] - a[0], dy = b[1] - a[1];
  const len = Math.hypot(dx, dy) || 1;
  const ux = dx / len, uy = dy / len;
  const head = Math.min(len * 0.6, size * 4.5 + 6);
  const half = head * 0.55;
  const base: Pt = [b[0] - ux * head, b[1] - uy * head];
  const back: Pt = [b[0] - ux * head * 0.85, b[1] - uy * head * 0.85];
  return {
    shaft: `M${f(a[0])} ${f(a[1])}L${f(back[0])} ${f(back[1])}`,
    head: `M${f(b[0])} ${f(b[1])}L${f(base[0] - uy * half)} ${f(base[1] + ux * half)}L${f(base[0] + uy * half)} ${f(base[1] - ux * half)}Z`,
  };
}

/** Pen strokes: a smooth curve through the midpoints of the recorded points. */
export function smooth(pts: Pt[]) {
  if (pts.length === 1) return `M${f(pts[0][0])} ${f(pts[0][1])}l0.01 0`;
  let d = `M${f(pts[0][0])} ${f(pts[0][1])}`;
  for (let i = 1; i < pts.length - 1; i++) {
    const mx = (pts[i][0] + pts[i + 1][0]) / 2, my = (pts[i][1] + pts[i + 1][1]) / 2;
    d += `Q${f(pts[i][0])} ${f(pts[i][1])} ${f(mx)} ${f(my)}`;
  }
  const last = pts[pts.length - 1];
  return d + `L${f(last[0])} ${f(last[1])}`;
}

export const box = (a: Pt, b: Pt) => ({ x: Math.min(a[0], b[0]), y: Math.min(a[1], b[1]), w: Math.abs(b[0] - a[0]), h: Math.abs(b[1] - a[1]) });

/** How a stroked or filled mark is drawn: path data plus paint. Text and blur are drawn apart. */
export type Paint = { d: string; stroke?: string; fill?: string; width?: number; opacity?: number; multiply?: boolean };
export function paints(m: Mark): Paint[] {
  switch (m.kind) {
    case 'pen': return [{ d: smooth(m.pts), stroke: m.color, width: m.size }];
    case 'highlight': return [{ d: smooth(m.pts), stroke: m.color, width: m.size, opacity: 0.45, multiply: true }];
    case 'arrow': {
      const p = arrowParts(m.a, m.b, m.size);
      return [{ d: p.shaft, stroke: m.color, width: m.size }, { d: p.head, fill: m.color, stroke: m.color, width: m.size * 0.6 }];
    }
    case 'rect': {
      const r = box(m.a, m.b);
      return [{ d: `M${f(r.x)} ${f(r.y)}h${f(r.w)}v${f(r.h)}h${f(-r.w)}Z`, stroke: m.color, width: m.size }];
    }
    case 'ellipse': {
      const r = box(m.a, m.b);
      const rx = r.w / 2, ry = r.h / 2, cx = r.x + rx, cy = r.y + ry;
      return [{ d: `M${f(cx - rx)} ${f(cy)}A${f(rx)} ${f(ry)} 0 1 0 ${f(cx + rx)} ${f(cy)}A${f(rx)} ${f(ry)} 0 1 0 ${f(cx - rx)} ${f(cy)}Z`, stroke: m.color, width: m.size }];
    }
    default: return [];
  }
}

/** Text gets a soft outline in the opposite tone, so it reads on any background. */
export const textOutline = (color: string) => (isDark(color) ? 'rgba(255,255,255,0.85)' : 'rgba(0,0,0,0.55)');
function isDark(hex: string) {
  const n = parseInt(hex.slice(1), 16);
  return ((n >> 16) & 255) * 0.299 + ((n >> 8) & 255) * 0.587 + (n & 255) * 0.114 < 90;
}

/** Scales down (a part of) a canvas in halving steps, which looks much better than one big step. */
export function resize(c: HTMLCanvasElement, w: number, h: number, from = { x: 0, y: 0, w: c.width, h: c.height }): HTMLCanvasElement {
  let cur = c, at = from;
  for (;;) {
    const nw = Math.max(w, Math.round(at.w / 2)), nh = Math.max(h, Math.round(at.h / 2));
    const out = document.createElement('canvas');
    out.width = nw; out.height = nh;
    const g = out.getContext('2d')!;
    g.imageSmoothingQuality = 'high';
    g.drawImage(cur, at.x, at.y, at.w, at.h, 0, 0, nw, nh);
    if (nw === w && nh === h) return out;
    cur = out; at = { x: 0, y: 0, w: nw, h: nh };
  }
}

/**
 * Draws marks onto the edited image's canvas: `m` maps original pixels to its pixels (from
 * geometryMatrix, then scaled when the canvas is smaller). Blur boxes hide whatever is under them.
 */
export function drawMarks(canvas: HTMLCanvasElement, marks: Mark[], m: DOMMatrix) {
  const g = canvas.getContext('2d')!;
  const scale = Math.hypot(m.a, m.b);
  // What the brush eraser brings back: the photo as it was before anything was drawn.
  let photo: HTMLCanvasElement | null = null;
  if (marks.some((k) => k.kind === 'rub')) {
    photo = document.createElement('canvas');
    photo.width = canvas.width; photo.height = canvas.height;
    photo.getContext('2d')!.drawImage(canvas, 0, 0);
  }
  for (const mk of marks) {
    g.save();
    if (mk.kind === 'rub') {
      // Only around the stroke, so a big photo doesn't need another whole copy for each one.
      const pad = (mk.size * scale) / 2 + 2;
      const at = mk.pts.map(([x, y]) => m.transformPoint(new DOMPoint(x, y)));
      const x = Math.max(0, Math.floor(Math.min(...at.map((p) => p.x)) - pad)), y = Math.max(0, Math.floor(Math.min(...at.map((p) => p.y)) - pad));
      const w = Math.min(canvas.width, Math.ceil(Math.max(...at.map((p) => p.x)) + pad)) - x, h = Math.min(canvas.height, Math.ceil(Math.max(...at.map((p) => p.y)) + pad)) - y;
      if (w > 0 && h > 0 && photo) {
        const piece = document.createElement('canvas');
        piece.width = w; piece.height = h;
        const q = piece.getContext('2d')!;
        q.setTransform(new DOMMatrix().translate(-x, -y).multiply(m));
        q.lineCap = 'round'; q.lineJoin = 'round'; q.strokeStyle = '#fff'; q.lineWidth = mk.size;
        q.stroke(new Path2D(smooth(mk.pts)));
        q.setTransform(1, 0, 0, 1, 0, 0);
        q.globalCompositeOperation = 'source-in';
        q.drawImage(photo, x, y, w, h, 0, 0, w, h);
        g.setTransform(1, 0, 0, 1, 0, 0);
        g.drawImage(piece, x, y);
      }
    } else if (mk.kind === 'blur') {
      // Shrunk until each block is one pixel, then enlarged: the detail is gone from the file, not
      // just smeared (a plain blur can be partly undone).
      const r = box(mk.a, mk.b);
      const p = m.transformPoint(new DOMPoint(r.x, r.y)), q = m.transformPoint(new DOMPoint(r.x + r.w, r.y + r.h));
      const x = Math.max(0, Math.floor(Math.min(p.x, q.x))), y = Math.max(0, Math.floor(Math.min(p.y, q.y)));
      const w = Math.min(canvas.width, Math.ceil(Math.max(p.x, q.x))) - x, h = Math.min(canvas.height, Math.ceil(Math.max(p.y, q.y))) - y;
      if (w > 0 && h > 0) {
        const block = Math.max(1, mk.size * scale);
        const small = resize(canvas, Math.max(1, Math.round(w / block)), Math.max(1, Math.round(h / block)), { x, y, w, h });
        g.setTransform(1, 0, 0, 1, 0, 0); // the canvas may still be turned from drawing the photo
        g.beginPath(); g.rect(x, y, w, h); g.clip();
        g.clearRect(x, y, w, h);
        g.imageSmoothingQuality = 'high';
        g.drawImage(small, x, y, w, h);
        g.filter = `blur(${block / 2}px)`;
        g.drawImage(small, x, y, w, h);
      }
    } else if (mk.kind === 'text') {
      g.setTransform(m);
      g.font = TEXT_FONT.replace('{size}', String(mk.size));
      g.textBaseline = 'alphabetic';
      g.lineJoin = 'round';
      g.lineWidth = mk.size * 0.14;
      g.strokeStyle = textOutline(mk.color);
      g.fillStyle = mk.color;
      const y = mk.at[1] + mk.size * 0.8;
      g.strokeText(mk.text, mk.at[0], y);
      g.fillText(mk.text, mk.at[0], y);
    } else {
      g.setTransform(m);
      for (const p of paints(mk)) {
        g.globalAlpha = p.opacity ?? 1;
        g.globalCompositeOperation = p.multiply ? 'multiply' : 'source-over';
        g.lineCap = 'round'; g.lineJoin = 'round';
        const path = new Path2D(p.d);
        if (p.fill) { g.fillStyle = p.fill; g.fill(path); }
        if (p.stroke && p.width) { g.strokeStyle = p.stroke; g.lineWidth = p.width; g.stroke(path); }
      }
    }
    g.restore();
  }
}
