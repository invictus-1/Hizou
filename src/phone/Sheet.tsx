// Panels that come up from the bottom, where a thumb reaches them. Pulled down, they go again.
import React, { useLayoutEffect, useRef } from 'react';
import { still } from '../motion';
import { cx, useOver } from '../ui';
import { useBack } from './back';

const OUT = 'cubic-bezier(.2,.8,.2,1)';

export function Sheet({ title, tall, children, onClose }: { title: string; tall?: boolean; children: React.ReactNode | ((close: () => void) => React.ReactNode); onClose: () => void }) {
  const over = useRef<HTMLDivElement>(null), box = useRef<HTMLDivElement>(null), shade = useRef<HTMLDivElement>(null), going = useRef(false);
  const held = useRef<{ y: number; at: number; by: number } | null>(null);
  useLayoutEffect(() => {
    if (still()) return;
    box.current!.animate([{ transform: 'translateY(100%)' }, { transform: 'none' }], { duration: 280, easing: OUT });
    shade.current!.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 200 });
  }, []);
  const close = () => {
    if (going.current) return;
    going.current = true;
    if (still()) return onClose();
    const from = held.current?.by ?? 0;
    shade.current!.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 200, fill: 'forwards' });
    box.current!.animate([{ transform: `translateY(${from}px)` }, { transform: 'translateY(100%)' }], { duration: 200, easing: 'cubic-bezier(.4,0,1,1)', fill: 'forwards' }).onfinish = onClose;
  };
  useBack(close);
  useOver(over);
  const move = (e: React.PointerEvent) => { const h = held.current; if (!h) return; h.by = Math.max(0, e.clientY - h.y); box.current!.style.transform = `translateY(${h.by}px)`; };
  const drop = () => {
    const h = held.current;
    if (!h) return;
    if (h.by > 120 || (h.by > 30 && h.by / (performance.now() - h.at) > 0.6)) return close();
    held.current = null;
    box.current!.style.transform = '';
    if (h.by && !still()) box.current!.animate([{ transform: `translateY(${h.by}px)` }, { transform: 'none' }], { duration: 180, easing: OUT });
  };
  return (
    <div ref={over} tabIndex={-1} className="ph-over" role="dialog" aria-modal="true" aria-label={title}>
      <div ref={shade} className="ph-shade" onClick={close} />
      <div ref={box} className={cx('ph-sheet', tall && 'tall')}>
        <div className="ph-grip" onPointerDown={(e) => { held.current = { y: e.clientY, at: performance.now(), by: 0 }; e.currentTarget.setPointerCapture(e.pointerId); }} onPointerMove={move} onPointerUp={drop} onPointerCancel={drop}><i /><b>{title}</b></div>
        <div className="ph-sheet-body">{typeof children === 'function' ? children(close) : children}</div>
      </div>
    </div>
  );
}

/** A row of choices, all in view. */
export function Choice<T extends string | number>({ label, bare, value, options, onChange }: { label: string; /** What stands above it says so already. */ bare?: boolean; value: T; options: Array<[T, string]>; onChange: (v: T) => void }) {
  return (
    <div className="ph-choice">{!bare && <span>{label}</span>}<div role="radiogroup" aria-label={label}>
      {options.map(([k, name]) => <button key={k} type="button" role="radio" aria-checked={value === k} onClick={() => onChange(k)}>{name}</button>)}</div></div>
  );
}
