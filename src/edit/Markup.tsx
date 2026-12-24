// From Gazou (src/Markup.tsx), the suite's picture viewer. Keep the two alike. Hizou adds the brush
// eraser, the ring that shows its size, and its own tool bar (MarkupBar).
import React, { useEffect, useRef, useState } from 'react';
import { box, COLORS, ImageRect, Mark, markSize, Paint, paints, Pt, smooth, textOutline, TEXT_FONT, Tool } from './marks';
import { cx, IconButton, IconName } from '../ui';
import { tr } from '../words';

let nextId = Date.now();

/**
 * The marks over the image, and (when `tool` is set) drawing new ones. `toScreen` maps original
 * image pixels to stage pixels; `src` is the original image, which blur boxes show blurred.
 */
export function MarksLayer(p: {
  img: ImageRect; toScreen: DOMMatrix; imgW: number; imgH: number; src: string;
  marks: Mark[]; tool: Tool | null; color: string; step: 0 | 1 | 2;
  onAdd: (m: Mark) => void; onRemove: (id: number) => void;
  /** Hizou: the light and colour filter, so a blur shows the colours it's saved with. */ tint?: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [draft, setDraft] = useState<Mark | null>(null);
  const [typing, setTyping] = useState<{ at: Pt; text: string } | null>(null);
  /** Where the brush eraser is, to show its size. */
  const [ring, setRing] = useState<Pt | null>(null);
  const drawing = useRef(false);
  const erasing = useRef(false);
  const t = p.toScreen;
  const k = Math.hypot(t.a, t.b); // screen pixels per image pixel

  const toImage = (e: React.PointerEvent): Pt => {
    const r = ref.current!.getBoundingClientRect();
    const q = t.inverse().transformPoint(new DOMPoint(e.clientX - r.left, e.clientY - r.top));
    return [Math.max(0, Math.min(p.imgW, q.x)), Math.max(0, Math.min(p.imgH, q.y))];
  };

  // A text box being typed commits when the tool changes or markup ends.
  const typingRef = useRef(typing);
  typingRef.current = typing;
  const commitText = () => {
    const ty = typingRef.current;
    if (ty && ty.text.trim()) p.onAdd({ id: nextId++, kind: 'text', color: p.color, size: markSize('text', p.step, p.imgW, p.imgH), at: ty.at, text: ty.text.trim() });
    setTyping(null);
  };
  useEffect(() => () => { commitText(); }, [p.tool]); // eslint-disable-line react-hooks/exhaustive-deps

  const eraseAt = (e: React.PointerEvent) => {
    for (const el of document.elementsFromPoint(e.clientX, e.clientY)) {
      if (el.hasAttribute?.('data-rub')) return;
      const id = (el as HTMLElement).dataset?.mark ?? el.getAttribute?.('data-mark');
      if (id) { p.onRemove(Number(id)); return; }
    }
  };

  function down(e: React.PointerEvent) {
    if (e.button !== 0 || !p.tool) return;
    e.stopPropagation();
    const at = toImage(e);
    if (p.tool === 'text') {
      // Keep the click from taking focus away from the text box it opens.
      e.preventDefault();
      if (typing) commitText(); else setTyping({ at, text: '' });
      return;
    }
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    if (p.tool === 'erase') { erasing.current = true; eraseAt(e); return; }
    drawing.current = true;
    const size = markSize(p.tool, p.step, p.imgW, p.imgH);
    const id = nextId++;
    if (p.tool === 'rub') setDraft({ id, kind: 'rub', size, pts: [at] });
    else if (p.tool === 'pen' || p.tool === 'highlight') setDraft({ id, kind: p.tool, color: p.color, size, pts: [at] });
    else if (p.tool === 'blur') setDraft({ id, kind: 'blur', size, a: at, b: at });
    else setDraft({ id, kind: p.tool, color: p.color, size, a: at, b: at });
  }
  function move(e: React.PointerEvent) {
    if (p.tool === 'rub' && e.pointerType === 'mouse') setRing(toImage(e));
    if (erasing.current) { eraseAt(e); return; }
    if (!drawing.current || !draft) return;
    let at = toImage(e);
    if ('pts' in draft) {
      const last = draft.pts[draft.pts.length - 1];
      if (Math.hypot(at[0] - last[0], at[1] - last[1]) * k < 2) return;
      setDraft({ ...draft, pts: [...draft.pts, at] });
    } else if ('b' in draft) {
      if (e.shiftKey) at = constrain(draft.kind, draft.a, at);
      setDraft({ ...draft, b: at });
    }
  }
  function up() {
    erasing.current = false;
    if (!drawing.current) return;
    drawing.current = false;
    const d = draft;
    setDraft(null);
    if (!d) return;
    // A click without a drag makes a dot with the pen, and nothing with the shapes.
    if ('b' in d && Math.hypot(d.b[0] - d.a[0], d.b[1] - d.a[1]) * k < 4) return;
    p.onAdd(d);
  }

  const all = draft ? [...p.marks, draft] : p.marks;
  const matrix = `matrix(${t.a} ${t.b} ${t.c} ${t.d} ${t.e} ${t.f})`;
  const cursor = p.tool === 'text' ? 'text' : p.tool === 'erase' ? 'cell' : p.tool === 'rub' ? 'none' : p.tool ? 'crosshair' : undefined;
  const typingAt = typing && t.transformPoint(new DOMPoint(typing.at[0], typing.at[1]));
  const textPx = markSize('text', p.step, p.imgW, p.imgH) * k;

  return (
    <div ref={ref} className={'hz-marks' + (p.tool ? ' is-drawing' : '') + (p.tool === 'erase' ? ' is-erasing' : '')} style={{ cursor }}
      onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up} onPointerLeave={() => setRing(null)}
      onMouseDown={(e) => { if (p.tool === 'text' && !(e.target instanceof HTMLInputElement)) e.preventDefault(); }}>
      <svg className="hz-marks-svg" width="100%" height="100%">
        <defs>
          <clipPath id="hz-marks-clip" clipPathUnits="userSpaceOnUse">
            <rect x={p.img.left} y={p.img.top} width={p.img.width} height={p.img.height} />
          </clipPath>
          {all.some((m) => m.kind === 'rub') && (
            <pattern id="hz-photo" patternUnits="userSpaceOnUse" x={0} y={0} width={p.imgW} height={p.imgH}>
              {/* The colours go on the photo here, not on each stroke: a filter on a perfectly straight
                  stroke has no area to work in, and the stroke would vanish. */}
              <image href={p.src} x={0} y={0} width={p.imgW} height={p.imgH} preserveAspectRatio="none" style={p.tint ? { filter: p.tint } : undefined} />
            </pattern>
          )}
          {all.filter((m) => m.kind === 'blur').map((m) => {
            const r = box((m as { a: Pt }).a, (m as { b: Pt }).b);
            return (
              <React.Fragment key={m.id}>
                <clipPath id={`hz-blur-clip-${m.id}`} clipPathUnits="userSpaceOnUse"><rect x={r.x} y={r.y} width={r.w} height={r.h} /></clipPath>
                <filter id={`hz-blur-${m.id}`} x={r.x - m.size * 4} y={r.y - m.size * 4} width={r.w + m.size * 8} height={r.h + m.size * 8} filterUnits="userSpaceOnUse">
                  <feGaussianBlur stdDeviation={m.size * 0.8} />
                </filter>
              </React.Fragment>
            );
          })}
        </defs>
        <g clipPath="url(#hz-marks-clip)">
          <g transform={matrix}>
            {all.map((m) => <MarkView key={m.id} m={m} src={p.src} w={p.imgW} h={p.imgH} tint={p.tint} />)}
            {p.tool === 'rub' && ring && (
              <g pointerEvents="none">
                <circle cx={ring[0]} cy={ring[1]} r={markSize('rub', p.step, p.imgW, p.imgH) / 2} fill="none" stroke="rgba(0,0,0,.6)" strokeWidth={3 / k} />
                <circle cx={ring[0]} cy={ring[1]} r={markSize('rub', p.step, p.imgW, p.imgH) / 2} fill="none" stroke="#fff" strokeWidth={1.5 / k} />
              </g>
            )}
          </g>
        </g>
      </svg>
      {typing && typingAt && (
        <input className="hz-marks-text" ref={(el) => { if (el && document.activeElement !== el) requestAnimationFrame(() => el.focus()); }}
          value={typing.text} placeholder={tr('Type, then Enter')}
          style={{ left: typingAt.x, top: typingAt.y, fontSize: textPx, color: p.color, WebkitTextStroke: `${textPx * 0.07}px ${textOutline(p.color)}` }}
          onChange={(e) => setTyping({ ...typing, text: e.target.value })}
          onPointerDown={(e) => e.stopPropagation()}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === 'Enter') commitText();
            else if (e.key === 'Escape') setTyping(null);
          }}
          onBlur={commitText} />
      )}
    </div>
  );
}

/** Shift: squares, circles and arrows at 45° steps. */
function constrain(kind: Mark['kind'], a: Pt, b: Pt): Pt {
  const dx = b[0] - a[0], dy = b[1] - a[1];
  if (kind === 'arrow') {
    const ang = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4);
    const len = Math.hypot(dx, dy);
    return [a[0] + Math.cos(ang) * len, a[1] + Math.sin(ang) * len];
  }
  const s = Math.max(Math.abs(dx), Math.abs(dy));
  return [a[0] + Math.sign(dx || 1) * s, a[1] + Math.sign(dy || 1) * s];
}

function PaintView({ p, id }: { p: Paint; id: number }) {
  return (
    <path d={p.d} data-mark={id} fill={p.fill ?? 'none'} stroke={p.stroke} strokeWidth={p.width} strokeLinecap="round" strokeLinejoin="round"
      opacity={p.opacity} style={p.multiply ? { mixBlendMode: 'multiply' } : undefined} />
  );
}

function MarkView({ m, src, w, h, tint }: { m: Mark; src: string; w: number; h: number; tint?: string }) {
  // The photo itself, painted back along the stroke. Not a mark you can tap away with the other eraser,
  // and what it rubbed out can't be tapped through it either.
  if (m.kind === 'rub') {
    return <path d={smooth(m.pts)} fill="none" stroke="url(#hz-photo)" strokeWidth={m.size} strokeLinecap="round" strokeLinejoin="round" data-rub />;
  }
  if (m.kind === 'blur') {
    const r = box(m.a, m.b);
    return (
      <g data-mark={m.id} style={tint ? { filter: tint } : undefined}>
        <image href={src} x={0} y={0} width={w} height={h} preserveAspectRatio="none" clipPath={`url(#hz-blur-clip-${m.id})`} filter={`url(#hz-blur-${m.id})`} data-mark={m.id} />
        <rect x={r.x} y={r.y} width={r.w} height={r.h} fill="transparent" data-mark={m.id} className="hz-marks-blurbox" />
      </g>
    );
  }
  if (m.kind === 'text') {
    return (
      <text x={m.at[0]} y={m.at[1]} dy={m.size * 0.8} data-mark={m.id} fill={m.color} stroke={textOutline(m.color)} strokeWidth={m.size * 0.14}
        strokeLinejoin="round" paintOrder="stroke" style={{ font: TEXT_FONT.replace('{size}', String(m.size)), whiteSpace: 'pre' }}>{m.text}</text>
    );
  }
  return <g data-mark={m.id}>{paints(m).map((p, i) => <PaintView key={i} p={p} id={m.id} />)}</g>;
}

const TOOLS: Array<{ tool: Tool; icon: IconName; label: string }> = [
  { tool: 'pen', icon: 'pen', label: tr('Pen') },
  { tool: 'highlight', icon: 'highlighter', label: tr('Highlighter') },
  { tool: 'arrow', icon: 'arrow', label: tr('Arrow (Shift: straight)') },
  { tool: 'rect', icon: 'square', label: tr('Rectangle (Shift: square)') },
  { tool: 'ellipse', icon: 'circle', label: tr('Ellipse (Shift: circle)') },
  { tool: 'text', icon: 'text', label: tr('Text') },
  { tool: 'blur', icon: 'blur', label: tr('Blur, to hide names, faces or numbers') },
];
const ERASERS: Array<{ tool: Tool; label: string; hint: string }> = [
  { tool: 'rub', label: tr('Brush'), hint: tr('Rub out parts of the drawing. The photo underneath stays.') },
  { tool: 'erase', label: tr('Whole mark'), hint: tr('Tap a line, shape, text or blur to take it away.') },
];

/** The markup tools: which one, its colour and size. The eraser has two ways of working. */
export function MarkupBar(p: { tool: Tool | null; onTool: (t: Tool) => void; eraser: Tool; color: string; onColor: (c: string) => void; step: 0 | 1 | 2; onStep: (s: 0 | 1 | 2) => void }) {
  const erasing = p.tool === 'rub' || p.tool === 'erase';
  return (
    <div className="hz-markbar">
      <div className="hz-ed-row" role="toolbar" aria-label={tr('Markup')}>
        {TOOLS.map((t) => <IconButton key={t.tool} icon={t.icon} label={t.label} active={p.tool === t.tool} onClick={() => p.onTool(t.tool)} />)}
        <IconButton icon="eraser" label={tr('Eraser')} active={erasing} onClick={() => p.onTool(p.eraser)} />
      </div>
      {erasing ? (
        <div className="hz-ed-row hz-eraser">
          <div className="hz-ed-chips" role="radiogroup" aria-label={tr('Eraser')}>
            {ERASERS.map((e) => (
              <button key={e.tool} type="button" role="radio" aria-checked={p.tool === e.tool} className={cx('hz-ratio', p.tool === e.tool && 'on')} onClick={() => p.onTool(e.tool)}>{e.label}</button>
            ))}
          </div>
          <p className="hz-ed-hint">{ERASERS.find((e) => e.tool === p.tool)?.hint}</p>
        </div>
      ) : (
        <div className="hz-ed-row">
          <div className="hz-swatches" role="radiogroup" aria-label={tr('Colour')}>
            {COLORS.map((c) => (
              <button key={c} type="button" role="radio" aria-checked={p.color === c} aria-label={c} className="hz-swatch" style={{ background: c }} onClick={() => p.onColor(c)} />
            ))}
          </div>
        </div>
      )}
      {p.tool !== 'erase' && (
        <div className="hz-sizes" role="radiogroup" aria-label={tr('Size')}>
          {([0, 1, 2] as const).map((s) => (
            <button key={s} type="button" role="radio" aria-checked={p.step === s} aria-label={[tr('Small'), tr('Medium'), tr('Large')][s]} className="hz-size-dot" onClick={() => p.onStep(s)}>
              <span style={{ width: 4 + s * 4, height: 4 + s * 4 }} />
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
