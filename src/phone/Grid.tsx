// The wall of pictures and videos. Like on the PC, only what's on screen exists in the page.
import React, { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { plan, rowAt, type Mode } from '../layout';
import { clock, coverUrl, date, label, many, quality, type Entry, type Library, type Sort } from '../model';
import { cx, Icon } from '../ui';
import { Sheet, useSeen } from '../Wall';
import { locale, tr } from '../words';

export type GridActs = { open: (i: number) => void; hold: (i: number) => void };

/** A tap opens, holding selects. Scrolling is neither. */
function useHold(acts: React.MutableRefObject<GridActs>, i: number) {
  const at = useRef({ x: 0, y: 0, t: 0, held: false });
  const stop = () => clearTimeout(at.current.t);
  useEffect(() => stop, []);
  return {
    onPointerDown: (e: React.PointerEvent) => { stop(); at.current = { x: e.clientX, y: e.clientY, held: false, t: window.setTimeout(() => { at.current.held = true; navigator.vibrate?.(12); acts.current.hold(i); }, 420) }; },
    onPointerMove: (e: React.PointerEvent) => { if (Math.hypot(e.clientX - at.current.x, e.clientY - at.current.y) > 10) stop(); },
    onPointerUp: stop, onPointerCancel: stop,
    onClick: () => { if (!at.current.held) acts.current.open(i); at.current.held = false; },
  };
}

/** Sheets that move at once. Each is a picture of its own in memory. */
const MOST = 30;

const Cell = memo(function Cell({ lib, e, i, acts, x: left, y, w, pic, names, sort, mark, live, go }: { lib: Library; e: Entry; i: number; /** Selecting: whether this one is. */ mark: boolean | null; acts: React.MutableRefObject<GridActs>; x: number; y: number; w: number; pic: number; /** On the wall, and whether it moves. */ live: boolean; go: boolean; names: boolean; sort: Sort['by'] }) {
  const r = e.row ?? e.folder.cover, src = r && coverUrl(lib, r), x = e.row ?? e.folder;
  const when = sort === 'created' ? x.created : sort === 'added' ? x.added : sort === 'played' ? x.played : x.modified;
  const sub = e.folder ? [e.folder.videos && many(e.folder.videos, 'video'), e.folder.images && many(e.folder.images, 'image')].filter(Boolean).join(', ') || tr('Empty')
    : [date(when), e.row.o > 0 && `O ${e.row.o}`].filter(Boolean).join(' · ');
  return (
    <div className={cx('hz-card ph-cell', e.folder && 'hz-card-folder', mark != null && 'picking', mark && 'picked')} style={{ transform: `translate(${left}px,${y}px)`, width: w }} data-file={e.row?.id} role={mark != null && e.row ? 'checkbox' : 'button'} aria-checked={mark != null && e.row ? mark : undefined} aria-label={e.folder ? e.folder.name : label(e.row)} {...useHold(acts, i)}>
      <div className="hz-pic" style={{ height: pic }}>
        {src ? <img src={src} alt="" decoding="async" draggable={false} /> : <Icon name={e.folder ? 'folder' : e.row.video ? 'film' : 'image'} size={28} />}
        {live && e.row && <Sheet item={e.row.item} at={e.row.modified} go={go} w={w} h={pic} />}
        {mark != null && e.row && <span className="ph-pick">{mark && <Icon name="check" size={16} />}</span>}
        {e.folder && <span className="hz-badge hz-badge-folder"><Icon name={e.folder.hidden === 1 || (e.folder.safe > 0 && e.folder.parent == null) ? 'lock' : 'folder'} size={14} /></span>}
        {e.row?.video && <span className="hz-badge">{[quality(e.row), e.row.dur > 0 && clock(e.row.dur)].filter(Boolean).join('  ')}</span>}
        {e.row?.fav && <span className="hz-fav"><Icon name="heart-on" size={15} /></span>}
        {e.row && e.row.resume > 5 && e.row.dur > 0 && <span className="hz-left"><i style={{ width: `${Math.min(100, (e.row.resume / e.row.dur) * 100)}%` }} /></span>}
      </div>
      {names && <><div className="hz-name">{e.folder ? e.folder.name : label(e.row)}</div><div className="hz-sub">{sub}</div></>}
    </div>
  );
});

const scrolls = new Map<string, number>();
export const forgetScrolls = () => scrolls.clear();
const month = new Intl.DateTimeFormat(locale(), { year: 'numeric', month: 'short' });

export function Grid({ lib, list, place, size, mode, sort, acts, head, seen, picked, wall, calm }: { lib: Library; list: Entry[]; /** Empty while nothing is being selected. */ picked: ReadonlySet<number>; place: string; size: number; mode: Mode; sort: Sort; acts: GridActs; /** Scrolls along above it. */ head?: React.ReactNode; /** The picture you were on when you closed it. */ seen: number; /** Every video in sight moves. */ wall: boolean; calm: boolean }) {
  const ref = useRef<HTMLDivElement>(null), top = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ w: 0, h: 0, head: 0 });
  const [[from, to], setRange] = useState([0, 0]);
  const live = useRef(acts);
  live.current = acts;
  const upright = useMemo(() => list.length > 0 && list.reduce((n, e) => n + (e.row ? (e.row.video ? 1 : -1) : e.folder.videos >= e.folder.images ? 1 : -1), 0) < 0, [list]);
  // A wall of pictures has no names under it: hold one to see what it's called.
  const names = !upright || list.some((e) => e.folder);
  const wide = upright ? size : size * 1.45;
  const p = useMemo(() => plan(list, mode, box.w, wide, upright, { gap: names ? 12 : 6, near: names ? 10 : 6, caption: names ? 42 : 0 }), [list, mode, box.w, wide, upright, names]);
  const settle = useRef(0), [span, setSpan] = useState([0, -1]), go = useSeen() && calm;
  const look = () => {
    const el = ref.current;
    if (!el || !box.w) return;
    const y = el.scrollTop - box.head, a = Math.max(0, rowAt(p, y - box.h * 0.6)), b = Math.min(p.rows - 1, rowAt(p, y + box.h * 1.6));
    setRange((was) => (was[0] === a && was[1] === b ? was : [a, b]));
    // What moves follows once the scrolling slows down: what only rushes past never starts.
    clearTimeout(settle.current);
    if (wall) settle.current = window.setTimeout(() => setSpan([p.first(rowAt(p, y)), p.first(Math.min(p.rows - 1, rowAt(p, y + box.h)) + 1) - 1]), 120);
  };
  useEffect(() => { look(); return () => clearTimeout(settle.current); }, [wall]);

  useLayoutEffect(() => {
    const el = ref.current!, see = new ResizeObserver(() => setBox({ w: el.clientWidth, h: el.clientHeight, head: top.current!.offsetHeight }));
    see.observe(el); see.observe(top.current!);
    return () => see.disconnect();
  }, []);
  useLayoutEffect(() => { if (box.w) ref.current!.scrollTop = scrolls.get(place) ?? 0; look(); }, [place, box.w > 0]);
  // Turning the phone or another size: what you were looking at stays.
  const was = useRef({ p, list });
  useLayoutEffect(() => {
    const o = was.current, el = ref.current!, y = el.scrollTop - box.head;
    was.current = { p, list };
    if (o.p !== p && o.list === list && y > 0 && o.p.rows && p.rows) el.scrollTop = p.top(p.rowOf(o.p.first(rowAt(o.p, y)))) + box.head;
    look();
  }, [p, box.h, box.head]);

  useLayoutEffect(() => {
    const el = ref.current!, r = seen < 0 || !box.w ? -1 : p.rowOf(seen);
    if (r < 0) return;
    const y = p.top(r) + box.head;
    if (y < el.scrollTop || y + p.tall(r) > el.scrollTop + box.h) { el.scrollTop = y - (box.h - p.tall(r)) / 2; look(); }
  }, [seen]);

  // For going through thousands: a handle at the edge, which says where you are.
  const [hint, setHint] = useState<string | null>(null), [busy, setBusy] = useState(false), rest = useRef(0);
  const handle = useRef<HTMLDivElement>(null), grabbed = useRef(false);
  const all = p.height + box.head, long = all > box.h * 5, track = Math.max(1, box.h - 72);
  const put = () => { const el = ref.current!; if (handle.current) handle.current.style.transform = `translateY(${(el.scrollTop / Math.max(1, el.scrollHeight - el.clientHeight)) * track}px)`; };
  const said = () => {
    const e = list[p.first(Math.min(p.rows - 1, rowAt(p, ref.current!.scrollTop - box.head + 8)))], x = e?.row ?? e?.folder;
    if (!x) return null;
    const k = sort.by;
    return k === 'name' ? [...(e.row ? label(e.row) : e.folder!.name)][0]?.toUpperCase() ?? null : k === 'modified' || k === 'created' || k === 'added' || k === 'played' ? (x[k] ? month.format(x[k]) : null) : null;
  };
  const scroll = () => {
    scrolls.set(place, ref.current!.scrollTop);
    look(); put();
    if (!long) return;
    setBusy(true); clearTimeout(rest.current); rest.current = window.setTimeout(() => { if (!grabbed.current) setBusy(false); }, 1400);
    if (grabbed.current) setHint(said());
  };
  const drag = (e: React.PointerEvent) => {
    if (!grabbed.current) return;
    const el = ref.current!, y = e.clientY - el.getBoundingClientRect().top - 36;
    el.scrollTop = Math.max(0, Math.min(1, y / track)) * (el.scrollHeight - el.clientHeight);
  };
  const letGo = () => { grabbed.current = false; setHint(null); rest.current = window.setTimeout(() => setBusy(false), 1400); };

  let moving = 0;
  const shown: React.ReactNode[] = [];
  if (box.w && list.length) for (let r = from; r <= Math.min(to, p.rows - 1); r++) p.cells(r).forEach(([x, w], c) => {
    const i = p.first(r) + c, e = list[i];
    const on = wall && i >= span[0] && i <= span[1] && !!e?.row?.video && !e.row.missing && (e.row.media & 4) > 0 && moving++ < MOST;
    if (e) shown.push(<Cell key={e.row ? 'f' + e.row.id : 'd' + e.folder.id} {...{ lib, e, i, names, x, w, go }} y={p.top(r)} live={on} mark={picked.size ? !!e.row && picked.has(e.row.id) : null} sort={sort.by} pic={p.pic(r)} acts={live} />);
  });
  return (
    <div className="ph-wall">
      <div ref={ref} className="ph-scroll" onScroll={scroll}><div ref={top}>{head}</div><div className="hz-space" style={{ height: p.height }}>{shown}</div></div>
      {long && <div ref={handle} className={cx('ph-fast', busy && 'on')} aria-hidden="true"
        onPointerDown={(e) => { if (!busy) return; grabbed.current = true; e.currentTarget.setPointerCapture(e.pointerId); clearTimeout(rest.current); setHint(said()); }} onPointerMove={drag} onPointerUp={letGo} onPointerCancel={letGo}>
        {hint && <span>{hint}</span>}<i /></div>}
    </div>
  );
}
