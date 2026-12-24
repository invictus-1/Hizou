// A strip of little pictures from all through the video: slide it along to look ahead, tap one to go there. They come
// from the sheet that was made with the cover, so nothing is read from the video itself.
import { useEffect, useLayoutEffect, useRef } from 'react';
import { clock } from '../model';
import { still } from '../motion';
import { sheetOf, type Shot } from '../Panels';
import { cx } from '../ui';
import { tr } from '../words';

const TALL = 52, GAP = 4;

export function Scenes({ shots, item, at, pos, dur, go, touched }: { shots: Shot[]; item: number; at: number; pos: number; dur: number; go: (t: number) => void; /** Somebody is using it. */ touched: () => void }) {
  const box = useRef<HTMLDivElement>(null), hand = useRef(0), first = useRef(true);
  // Upright ones are cut a little at the top and bottom, or they'd be too narrow to see anything, or to hit.
  const { w: sw, h: sh } = shots[0], wide = Math.max(42, Math.round((sw * TALL) / sh)), k = Math.max(wide / sw, TALL / sh), step = wide + GAP;
  let now = 0;
  shots.forEach((s, i) => { if (s.t <= pos + 0.01) now = i; });
  // It follows the video, until a few seconds after somebody slid it.
  const follow = () => {
    const el = box.current, to = now * step;
    if (!el || performance.now() < hand.current || Math.abs(el.scrollLeft - to) < 1) return;
    el.scrollTo({ left: to, behavior: first.current || still() || Math.abs(el.scrollLeft - to) > el.clientWidth ? 'instant' : 'smooth' });
    first.current = false;
  };
  useLayoutEffect(() => { first.current = true; hand.current = 0; }, [item]);
  useLayoutEffect(follow, [now, step, item]);
  useEffect(() => { const t = setInterval(follow, 1000); return () => clearInterval(t); });
  const hold = () => { hand.current = performance.now() + 4000; touched(); };
  return (
    <div ref={box} className="ph-scenes" role="group" aria-label={tr('Moments of this video')} style={{ height: TALL + 4 }} onTouchStart={hold} onTouchMove={hold}>
      <div style={{ padding: `2px calc(50% - ${wide / 2}px)`, gap: GAP }}>{shots.map((s, i) => (
        <button key={i} type="button" tabIndex={-1} className={cx(i === now && 'on')} aria-label={tr('Go to {time}', { time: clock(s.t) })} aria-current={i === now || undefined} style={{ width: wide, height: TALL }} onClick={() => { hand.current = 0; touched(); go(Math.min(s.t, dur || s.t)); }}>
          <i style={{ width: s.w, height: s.h, transform: `translate(${(wide - s.w * k) / 2}px,${(TALL - s.h * k) / 2}px) scale(${k})`, backgroundImage: `url(${sheetOf(item, at)})`, backgroundPosition: `-${s.x}px -${s.y}px` }} /><em>{clock(s.t)}</em></button>))}</div></div>
  );
}
