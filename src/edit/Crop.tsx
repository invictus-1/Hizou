// From Gazou (src/Crop.tsx), the suite's picture viewer. Keep the two alike.
import React, { useRef } from 'react';
import type { Rect } from './edit';
import type { ImageRect } from './marks';

type Handle = 'move' | 'n' | 's' | 'e' | 'w' | 'ne' | 'nw' | 'se' | 'sw';
const HANDLES: Handle[] = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'];
const MIN = 0.02;

/**
 * Crop rectangle over the displayed image. `rect` is normalised to the image (0..1);
 * `ratio` is width/height in image pixels, or null for free.
 */
export function CropOverlay({ img, rect, ratio, imgAspect, pixels, onChange }: {
  img: ImageRect; rect: Rect; ratio: number | null; imgAspect: number; pixels: { w: number; h: number }; onChange: (r: Rect) => void;
}) {
  const start = useRef<{ h: Handle; x: number; y: number; r: Rect } | null>(null);
  // Ratio in normalised units: (w * W) / (h * H) = ratio  →  w / h = ratio / imgAspect
  const nr = ratio ? ratio / imgAspect : null;

  function down(h: Handle) {
    return (e: React.PointerEvent) => {
      e.stopPropagation();
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
      start.current = { h, x: e.clientX, y: e.clientY, r: rect };
    };
  }
  function move(e: React.PointerEvent) {
    const s = start.current;
    if (!s) return;
    const dx = (e.clientX - s.x) / img.width, dy = (e.clientY - s.y) / img.height;
    let { x, y, w, h } = s.r;
    if (s.h === 'move') {
      x = Math.min(1 - w, Math.max(0, x + dx));
      y = Math.min(1 - h, Math.max(0, y + dy));
      onChange({ x, y, w, h });
      return;
    }
    if (nr) {
      // Ratio locked: corners only. The opposite corner stays put; width drives, height follows.
      const west = s.h.includes('w'), north = s.h.includes('n');
      const ax = west ? x + w : x, ay = north ? y + h : y; // anchor
      const maxW = Math.min(west ? ax : 1 - ax, (north ? ay : 1 - ay) * nr);
      const nw = Math.max(MIN, Math.min(maxW, w + (west ? -dx : dx)));
      const nh = nw / nr;
      onChange({ x: west ? ax - nw : ax, y: north ? ay - nh : ay, w: nw, h: nh });
      return;
    }
    let l = x, t = y, r = x + w, b = y + h;
    if (s.h.includes('w')) l = Math.min(r - MIN, Math.max(0, l + dx));
    if (s.h.includes('e')) r = Math.max(l + MIN, Math.min(1, r + dx));
    if (s.h.includes('n')) t = Math.min(b - MIN, Math.max(0, t + dy));
    if (s.h.includes('s')) b = Math.max(t + MIN, Math.min(1, b + dy));
    onChange({ x: l, y: t, w: r - l, h: b - t });
  }
  const up = () => { start.current = null; };

  const px = { left: img.left + rect.x * img.width, top: img.top + rect.y * img.height, width: rect.w * img.width, height: rect.h * img.height };
  return (
    <div className="hz-crop" onPointerMove={move} onPointerUp={up} onPointerCancel={up}>
      <div className="hz-crop-shade" style={{ left: img.left, top: img.top, width: img.width, height: img.height,
        clipPath: `polygon(0 0, 100% 0, 100% 100%, 0 100%, 0 0, ${rect.x * 100}% ${rect.y * 100}%, ${rect.x * 100}% ${(rect.y + rect.h) * 100}%, ${(rect.x + rect.w) * 100}% ${(rect.y + rect.h) * 100}%, ${(rect.x + rect.w) * 100}% ${rect.y * 100}%, ${rect.x * 100}% ${rect.y * 100}%)` }} />
      <div className="hz-crop-box" style={px} onPointerDown={down('move')}>
        <div className="hz-crop-thirds" />
        {HANDLES.filter((h) => !nr || h.length === 2).map((h) => <span key={h} className={'hz-crop-h hz-crop-' + h} onPointerDown={down(h)} />)}
        <span className="hz-crop-size">{Math.round(rect.w * pixels.w)} × {Math.round(rect.h * pixels.h)}</span>
      </div>
    </div>
  );
}

/** The largest rect of the given ratio, centred. */
export function centredRect(ratio: number | null, imgAspect: number): Rect {
  if (!ratio) return { x: 0, y: 0, w: 1, h: 1 };
  const nr = ratio / imgAspect;
  let w = 1, h = 1 / nr;
  if (h > 1) { h = 1; w = nr; }
  return { x: (1 - w) / 2, y: (1 - h) / 2, w, h };
}
