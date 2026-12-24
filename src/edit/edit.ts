// From Gazou (src/edit.ts), the suite's picture viewer. Keep the two alike.
// Pending edits: geometry (rotate, flip, crop), adjustments and markup, and how they are rendered
// and saved. The on-screen preview and the saved file use the same maths, so what you see is what
// is saved.
import { drawMarks, geometryMatrix, Mark, resize } from './marks';
import { tr } from '../words';

export type Adjust = { b: number; c: number; s: number; w: number };
export type Rect = { x: number; y: number; w: number; h: number }; // normalised 0..1
export type Edits = { turns: number; flipH: boolean; flipV: boolean; crop: Rect | null; adj: Adjust; marks: Mark[] };

export const NO_ADJUST: Adjust = { b: 0, c: 0, s: 0, w: 0 };
export const NO_EDITS: Edits = { turns: 0, flipH: false, flipV: false, crop: null, adj: NO_ADJUST, marks: [] };

export const hasAdjust = (a: Adjust) => a.b !== 0 || a.c !== 0 || a.s !== 0 || a.w !== 0;
export const hasGeometry = (e: Edits, withCrop = true) => e.turns % 4 !== 0 || e.flipH || e.flipV || (withCrop && !!e.crop);
export const isDirty = (e: Edits) => hasGeometry(e) || hasAdjust(e.adj) || e.marks.length > 0;

/** Per-channel linear transfer after saturation: out = slope * in + intercept. */
export function adjustParams(a: Adjust) {
  const sat = 1 + a.s / 100;
  const C = 1 + a.c / 100;
  const off = (a.b / 100) * 0.3 + (0.5 - 0.5 * C);
  const k = (a.w / 100) * 0.12;
  return {
    sat,
    r: { slope: C * (1 + k), intercept: off },
    g: { slope: C * (1 + k * 0.25), intercept: off },
    b: { slope: C * (1 - k), intercept: off },
  };
}

/** Applies adjustments to RGBA pixels in place (the same maths as the SVG filter in Adjustments.tsx). */
export function applyAdjust(data: Uint8ClampedArray, a: Adjust) {
  const p = adjustParams(a);
  const s = p.sat;
  const m = [
    0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s,
    0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s,
    0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s,
  ];
  const clamp = (v: number) => (v < 0 ? 0 : v > 1 ? 1 : v);
  for (let i = 0; i < data.length; i += 4) {
    const r = data[i] / 255, g = data[i + 1] / 255, b = data[i + 2] / 255;
    const r1 = clamp(m[0] * r + m[1] * g + m[2] * b);
    const g1 = clamp(m[3] * r + m[4] * g + m[5] * b);
    const b1 = clamp(m[6] * r + m[7] * g + m[8] * b);
    data[i] = clamp(p.r.slope * r1 + p.r.intercept) * 255;
    data[i + 1] = clamp(p.g.slope * g1 + p.g.intercept) * 255;
    data[i + 2] = clamp(p.b.slope * b1 + p.b.intercept) * 255;
  }
}

/** Rotates and flips the source (already EXIF-oriented by the browser), then crops. */
export function renderGeometry(src: CanvasImageSource, w: number, h: number, e: Edits, withCrop = true): HTMLCanvasElement {
  const turns = ((e.turns % 4) + 4) % 4;
  const odd = turns % 2 === 1;
  const rw = odd ? h : w, rh = odd ? w : h;
  const c1 = document.createElement('canvas');
  c1.width = rw; c1.height = rh;
  const g = c1.getContext('2d')!;
  g.translate(rw / 2, rh / 2);
  g.scale(e.flipH ? -1 : 1, e.flipV ? -1 : 1);
  g.rotate((turns * Math.PI) / 2);
  g.drawImage(src, -w / 2, -h / 2, w, h);
  if (!withCrop || !e.crop) return c1;
  const cx = Math.round(e.crop.x * rw), cy = Math.round(e.crop.y * rh);
  const cw = Math.max(1, Math.round(e.crop.w * rw)), ch = Math.max(1, Math.round(e.crop.h * rh));
  const c2 = document.createElement('canvas');
  c2.width = cw; c2.height = ch;
  c2.getContext('2d')!.drawImage(c1, cx, cy, cw, ch, 0, 0, cw, ch);
  return c2;
}

const MIME: Record<string, [string, number | undefined]> = {
  jpg: ['image/jpeg', 0.95], jpeg: ['image/jpeg', 0.95], jfif: ['image/jpeg', 0.95], jpe: ['image/jpeg', 0.95],
  png: ['image/png', undefined], webp: ['image/webp', 0.95],
  // The canvas can't write these; it sends PNG and the backend converts.
  bmp: ['image/png', undefined], dib: ['image/png', undefined], tif: ['image/png', undefined], tiff: ['image/png', undefined],
};
export const saveableExt = (e: string) => e in MIME;

/** Export settings: a smaller size (width × height) and a JPEG/WebP quality (0..1). */
export type EncodeOptions = { width?: number; height?: number; quality?: number };

/** The edited image's size before any export resizing. */
export function editedSize(src: HTMLImageElement, e: Edits) {
  const g = geometryMatrix(src.naturalWidth, src.naturalHeight, e, true);
  return { w: g.w, h: g.h };
}

/** Renders the final image (geometry, adjustments, markup) at full size. */
export function render(src: HTMLImageElement, e: Edits): HTMLCanvasElement {
  const canvas = renderGeometry(src, src.naturalWidth, src.naturalHeight, e, true);
  if (hasAdjust(e.adj)) {
    const g = canvas.getContext('2d')!;
    const img = g.getImageData(0, 0, canvas.width, canvas.height);
    applyAdjust(img.data, e.adj);
    g.putImageData(img, 0, 0);
  }
  if (e.marks.length) drawMarks(canvas, e.marks, geometryMatrix(src.naturalWidth, src.naturalHeight, e, true).m);
  return canvas;
}

/** Renders the final image and encodes it for `targetExt`. */
export async function encode(src: HTMLImageElement, e: Edits, targetExt: string, opts: EncodeOptions = {}): Promise<Uint8Array> {
  let canvas = render(src, e);
  if (opts.width && opts.height && (opts.width < canvas.width || opts.height < canvas.height)) canvas = resize(canvas, opts.width, opts.height);
  const [mime, q0] = MIME[targetExt] ?? MIME.png;
  const q = q0 == null ? undefined : opts.quality ?? q0;
  if (mime === 'image/jpeg') {
    // JPEG has no transparency: put transparent areas on white rather than black.
    const flat = document.createElement('canvas');
    flat.width = canvas.width; flat.height = canvas.height;
    const g = flat.getContext('2d')!;
    g.fillStyle = '#ffffff'; g.fillRect(0, 0, flat.width, flat.height); g.drawImage(canvas, 0, 0);
    return toBytes(flat, mime, q);
  }
  return toBytes(canvas, mime, q);
}

function toBytes(c: HTMLCanvasElement, mime: string, q?: number): Promise<Uint8Array> {
  return new Promise((resolve, reject) =>
    c.toBlob((b) => (b ? b.arrayBuffer().then((a) => resolve(new Uint8Array(a)), reject) : reject(new Error(tr('Could not encode the image.')))), mime, q));
}
