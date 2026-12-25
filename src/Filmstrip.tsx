// The strip of small pictures under a big one: tap one to go there, or slide it along. Only the ones in
// sight exist, so it doesn't matter how many there are.
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { coverUrl, label, type Library, type Row } from './model';
import { still } from './motion';
import { cx, Icon } from './ui';
import { tr } from './words';

export function Filmstrip({ lib, rows, at, go, touched, size = 46 }: { lib: Library; rows: Row[]; at: number; go: (i: number) => void; /** Somebody is using it. */ touched?: () => void; size?: number }) {
  const step = size + 4, box = useRef<HTMLDivElement>(null), [[from, to], setRange] = useState([0, 0]), [near, setNear] = useState(at);
  /** It's being slid by hand, and not just following along. */
  const hand = useRef(false), rest = useRef(0), first = useRef(true), drag = useRef<{ x: number; left: number; moved: boolean } | null>(null);
  const wide = () => box.current!.clientWidth;
  const look = () => {
    const x = box.current!.scrollLeft, a = Math.max(0, Math.floor((x - wide()) / step)), b = Math.min(rows.length - 1, Math.ceil((x + wide()) / step));
    setRange((r) => (Math.abs(r[0] - a) < 4 && Math.abs(r[1] - b) < 4 && r[1] < rows.length && r[0] <= Math.max(0, (x - wide() / 2) / step) && r[1] >= Math.min(rows.length - 1, (x + wide() / 2) / step) ? r : [a, b]));
  };
  const center = (i: number, smooth: boolean) => box.current!.scrollTo({ left: i * step, behavior: smooth && !still() ? 'smooth' : 'instant' });
  useLayoutEffect(() => {
    if (!hand.current) { const far = Math.abs(box.current!.scrollLeft / step - at); center(at, !first.current && far < 30); first.current = false; }
    setNear(at); look();
  }, [at, rows.length, step]);
  useEffect(() => {
    // (Once more after the strip is gone, now and then.)
    const see = new ResizeObserver(() => { if (!box.current) return; center(live.current.at, false); look(); });
    see.observe(box.current!);
    return () => { see.disconnect(); clearTimeout(rest.current); };
  }, []);
  const live = useRef({ at, go, n: rows.length }); live.current = { at, go, n: rows.length };
  const scroll = () => {
    look();
    if (!hand.current) return;
    touched?.();
    const i = Math.max(0, Math.min(live.current.n - 1, Math.round(box.current!.scrollLeft / step)));
    setNear(i);
    // It goes there once the strip comes to rest, so that sliding past a video doesn't start it.
    clearTimeout(rest.current);
    rest.current = window.setTimeout(() => {
      if (drag.current || !box.current) return;
      hand.current = false;
      if (i !== live.current.at) live.current.go(i); else center(i, true);
    }, 160);
  };
  const tap = (i: number) => { touched?.(); if (drag.current?.moved) return; hand.current = false; clearTimeout(rest.current); if (i === at) center(i, true); else go(i); };
  const shown = [];
  for (let i = from; i <= Math.min(to, rows.length - 1); i++) {
    const r = rows[i], src = coverUrl(lib, r);
    shown.push(<button key={r.id} type="button" tabIndex={-1} className={cx(i === near && 'on')} style={{ left: i * step, width: size }} aria-label={label(r)} aria-current={i === at || undefined} onClick={() => tap(i)}>
      {src ? <img src={src} alt="" loading="lazy" decoding="async" draggable={false} /> : <Icon name={r.video ? 'film' : 'image'} size={16} />}{r.video && <i><Icon name="play" size={12} /></i>}</button>);
  }
  return (
    <div ref={box} className="hz-film" role="group" aria-label={tr('Small pictures')} style={{ height: size + 8 }} onScroll={scroll} onTouchStart={() => { hand.current = true; touched?.(); }}
      onWheel={(e) => { e.stopPropagation(); hand.current = true; box.current!.scrollLeft += e.deltaY || e.deltaX; }}
      // A mouse drags it along. Fingers scroll it by themselves.
      onPointerDown={(e) => { e.stopPropagation(); if (e.pointerType === 'mouse' && e.button === 0) drag.current = { x: e.clientX, left: box.current!.scrollLeft, moved: false }; }}
      onPointerMove={(e) => { const d = drag.current; if (!d) return; if (!(e.buttons & 1)) { drag.current = null; return; } if (!d.moved && Math.abs(e.clientX - d.x) < 5) return; if (!d.moved) { d.moved = true; hand.current = true; e.currentTarget.setPointerCapture(e.pointerId); } box.current!.scrollLeft = d.left - (e.clientX - d.x); }}
      onPointerUp={() => { const d = drag.current; drag.current = null; if (d?.moved) scroll(); }} onPointerCancel={() => { drag.current = null; }}>
      <div style={{ width: (rows.length - 1) * step + size, margin: `0 calc(50% - ${size / 2}px)` }}>{shown}</div></div>
  );
}
