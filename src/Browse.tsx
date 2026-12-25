// The grid, the flow and the list. Only the rows on screen exist in the page, so 100 files and 100,000 files
// scroll the same.
import React, { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { bytes, clock, coverUrl, date, label, many, mediaUrl, quality, same, SORTS, type Entry, type Library, type Sort, type SortKey } from './model';
import { above, GAP, plan, rowAt, type Mode } from './layout';
import { cx, Icon } from './ui';
import { Film, liveAs, Sheet, useSeen, type Live } from './Wall';
import { lang, tr } from './words';

export type Acts = { open: (i: number) => void; behind: (i: number) => void; tap: (i: number, x: number, y: number) => void; drag: (i: number) => void; info: (i: number) => void; menu: (i: number, x: number, y: number) => void; pick: (i: number, range: boolean) => void };

/** Ctrl or Shift selects; once something is selected, so does a plain click. */
const click = (acts: Acts, i: number, e: Entry, selecting: boolean) => (ev: React.MouseEvent) => (e.row && (ev.ctrlKey || ev.shiftKey || selecting) ? acts.pick(i, ev.shiftKey) : acts.tap(i, ev.clientX, ev.clientY));
/** The middle button puts a video in a tab, for later. Without the first part, Windows starts its scrolling instead. */
const middle = (acts: React.MutableRefObject<Acts>, i: number) => ({
  onMouseDown: (ev: React.MouseEvent) => { if (ev.button === 1) ev.preventDefault(); },
  onAuxClick: (ev: React.MouseEvent) => { if (ev.button === 1) acts.current.behind(i); },
});
/** Dragging a file carries it out of Hizou, into a chat or a folder. */
const drag = (acts: React.MutableRefObject<Acts>, i: number) => (ev: React.DragEvent) => { ev.preventDefault(); acts.current.drag(i); };

type At = React.MutableRefObject<(i: number) => void>;
/** What a screen reader hears of a card: which of how many, and whether it's selected. The keyboard is really on the one
 *  you're on. A card reached with Tab becomes that one; a mouse button that goes down doesn't move anything yet. */
const told = (i: number, n: number, stop: boolean, focus: boolean, on: boolean, at: At) => ({
  role: 'option', tabIndex: stop ? 0 : -1, 'aria-selected': on, 'aria-posinset': i + 1, 'aria-setsize': n,
  onFocus: (ev: React.FocusEvent) => { if (!focus && ev.target === ev.currentTarget && ev.target.matches(':focus-visible')) at.current(i); },
});

const Card = memo(function Card({ lib, e, i, n, stop, focus, on, selecting, sort, acts, at, x, y, w, pic, live, go }: {
  lib: Library; e: Entry; i: number; /** Of so many. */ n: number; /** The one card Tab stops at. */ stop: boolean; focus: boolean; on: boolean; selecting: boolean; sort: SortKey; acts: React.MutableRefObject<Acts>; at: At; x: number; y: number; w: number; pic: number; /** On the wall: what plays here, and whether it moves. */ live: Live; go: boolean;
}) {
  const [hover, setHover] = useState(false);
  const timer = useRef(0);
  useEffect(() => () => clearTimeout(timer.current), []);
  const r = e.row ?? e.folder.cover;
  const src = r && coverUrl(lib, r);
  const f = e.row ?? e.folder;
  const when = sort === 'created' ? f.created : sort === 'added' ? f.added : sort === 'played' ? f.played : f.modified;
  const fact = sort === 'size' ? bytes(f.size) : sort === 'o' ? `O ${f.o.toLocaleString(lang)}` : sort === 'plays' ? many(f.plays, 'play') : date(when) || tr('Not played');
  const sub = e.folder
    ? [e.folder.videos && many(e.folder.videos, 'video'), e.folder.images && many(e.folder.images, 'image')].filter(Boolean).join(', ')
    : [fact, e.row.plays > 0 && sort !== 'plays' && many(e.row.plays, 'play'), e.row.o > 0 && sort !== 'o' && `O ${e.row.o}`].filter(Boolean).join(' · ');
  return (
    <div className={cx('hz-card', focus && 'hz-focus', on && 'hz-on', e.folder && 'hz-card-folder')} style={{ transform: `translate(${x}px,${y}px)`, width: w }} data-i={i} data-file={e.row?.id} {...told(i, n, stop, focus, on, at)} aria-label={e.folder ? e.folder.name : label(e.row)}
      draggable={!!e.row} onDragStart={drag(acts, i)} {...middle(acts, i)} onClick={(ev) => click(acts.current, i, e, selecting)(ev)} onContextMenu={(ev) => { ev.preventDefault(); acts.current.menu(i, ev.clientX, ev.clientY); }}
      onMouseEnter={() => { if (e.row && e.row.media & 2) timer.current = window.setTimeout(() => setHover(true), 120); }}
      onMouseLeave={() => { clearTimeout(timer.current); setHover(false); }}>
      <div className="hz-pic" style={{ height: pic }}>
        {src ? <img src={src} alt="" decoding="async" draggable={false} /> : <Icon name={e.folder ? 'folder' : e.row.video ? 'film' : 'image'} size={32} />}
        {live === 'film' && e.row && <Film item={e.row.item} at={e.row.modified} go={go} />}
        {live === 'sheet' && e.row && <Sheet item={e.row.item} at={e.row.modified} go={go} w={w} h={pic} />}
        {hover && !live && e.row && <video src={mediaUrl(`preview/${e.row.item}.mp4?${e.row.modified}`)} autoPlay muted loop playsInline />}
        {e.folder && <span className="hz-badge hz-badge-folder"><Icon name="folder" size={14} /></span>}
        {e.row?.video && <span className="hz-badge">{[quality(e.row), e.row.dur > 0 && clock(e.row.dur)].filter(Boolean).join('  ')}</span>}
        {e.row?.fav && <span className="hz-fav"><Icon name="heart-on" size={16} /></span>}
        {e.row && e.row.resume > 5 && e.row.dur > 0 && <span className="hz-left"><i style={{ width: `${Math.min(100, (e.row.resume / e.row.dur) * 100)}%` }} /></span>}
        {e.row && <button type="button" className={cx('hz-tick', (on || selecting) && 'hz-tick-on')} tabIndex={-1} role="checkbox" aria-checked={on} aria-label={tr('Select {name}', { name: label(e.row) })} title={tr('Select')} onClick={(ev) => { ev.stopPropagation(); acts.current.pick(i, ev.shiftKey); }}>{on && <Icon name="check" size={16} />}</button>}
        {e.row && <button type="button" className="hz-more" tabIndex={-1} aria-label={tr('Details')} title={tr('Details')} onClick={(ev) => { ev.stopPropagation(); acts.current.info(i); }}><Icon name="info" /></button>}
      </div>
      <div className="hz-name" title={e.folder ? e.folder.name : e.row.name}>{e.folder ? e.folder.name : label(e.row)}</div>
      <div className="hz-sub">{sub}</div>
    </div>
  );
});

const COLUMNS: Array<[SortKey | 'where', string]> = [['name', tr('Name')], ['where', tr('Folder')], ['modified', tr('Modified')], ['created', tr('Created')], ['added', tr('Added')], ['dur', tr('Length')], ['size', tr('Size')], ['plays', tr('Plays')], ['o', 'O'], ['played', tr('Last played')]];

const Line = memo(function Line({ lib, e, i, n, stop, focus, on, selecting, acts, at, style }: { lib: Library; e: Entry; i: number; n: number; stop: boolean; focus: boolean; on: boolean; selecting: boolean; acts: React.MutableRefObject<Acts>; at: At; style: React.CSSProperties }) {
  const x = e.row ?? e.folder, r = e.row ?? e.folder.cover, src = r && coverUrl(lib, r);
  return (
    <div className={cx('hz-line', focus && 'hz-focus', on && 'hz-on')} style={style} data-i={i} {...told(i, n, stop, focus, on, at)} draggable={!!e.row} onDragStart={drag(acts, i)} {...middle(acts, i)} onClick={(ev) => click(acts.current, i, e, selecting)(ev)}
      onContextMenu={(ev) => { ev.preventDefault(); acts.current.menu(i, ev.clientX, ev.clientY); }}>
      <span className="hz-line-name"><span className="hz-mini">{e.folder ? <Icon name="folder" /> : src && <img src={src} alt="" decoding="async" draggable={false} />}</span><b>{e.folder ? e.folder.name : label(e.row)}</b></span>
      <span>{e.row ? lib.folders.get(e.row.folder)?.name : many(e.folder.videos + e.folder.images, 'file')}</span>
      <span>{date(x.modified)}</span><span>{date(x.created)}</span><span>{date(x.added)}</span><span>{x.dur > 0 && clock(x.dur)}</span><span>{bytes(x.size)}</span>
      <span>{x.plays || ''}</span><span>{x.o || ''}</span><span>{date(x.played)}</span>
    </div>
  );
});

const scrolls = new Map<string, number>();

export function Browse({ lib, list, place, size, shapes, mode, sort, onSort, acts, focus, setFocus, picked, wall, calm }: {
  lib: Library; list: Entry[]; place: string; size: number; /** Goes up when pictures turned out to have other shapes. */ shapes: number; mode: Mode; sort: Sort; onSort: (by: SortKey) => void;
  acts: Acts; focus: number; setFocus: (i: number) => void; picked: Set<number>;
  /** Everything in sight plays. */ wall: boolean; /** Nothing lies over the library: the wall moves. */ calm: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ w: 0, h: 0 });
  const [top, setTop] = useState(0);
  const live = useRef(acts);
  live.current = acts;
  const at = useRef(setFocus);
  at.current = setFocus;
  /** The card the keyboard goes to as soon as it's in the page. */
  const want = useRef(-1);

  useLayoutEffect(() => {
    const el = ref.current!;
    const see = new ResizeObserver(() => setBox({ w: el.clientWidth, h: el.clientHeight }));
    see.observe(el);
    return () => see.disconnect();
  }, []);
  // Going back to a place returns to where you were in it.
  useLayoutEffect(() => { const t = scrolls.get(place) ?? 0; ref.current!.scrollTop = t; setTop(ref.current!.scrollTop); }, [place, box.w > 0]);

  const upright = useMemo(() => list.length > 0 && list.reduce((n, e) => n + (e.row ? (e.row.video ? 1 : -1) : e.folder.videos >= e.folder.images ? 1 : -1), 0) < 0, [list]);
  const p = useMemo(() => plan(list, mode, box.w, size, upright), [list, mode, box.w, size, upright, mode === 'flow' && shapes]);

  // When the layout changes (details opening, a new size, another view), what you were looking at stays where it was.
  const was = useRef({ p, list, place, ready: false });
  useLayoutEffect(() => {
    const el = ref.current!, o = was.current;
    was.current = { p, list, place, ready: box.w > 0 };
    if (!o.ready || !box.w || o.p === p || o.list !== list || o.place !== place || !list.length) return;
    const r = focus >= 0 ? o.p.rowOf(focus) : -1, seen = r >= 0 && o.p.top(r) + o.p.tall(r) > top && o.p.top(r) < top + box.h;
    if (top <= 0) {
      // At the start you stay at the start, unless that hides the file you're on.
      const n = seen ? p.rowOf(focus) : 0, end = p.top(n) + p.tall(n) - box.h;
      if (seen && end > 0) { el.scrollTop = end; setTop(el.scrollTop); }
      return;
    }
    const at = rowAt(o.p, top), i = seen ? focus : o.p.first(Math.min(o.p.rows - 1, top - o.p.top(at) > o.p.tall(at) / 2 ? at + 1 : at));
    el.scrollTop = top + p.top(p.rowOf(i)) - o.p.top(o.p.rowOf(i));
    setTop(el.scrollTop);
  }, [p]);

  const on = useRef<Entry>();
  useEffect(() => {
    const was = on.current, now = list[focus];
    on.current = now;
    // The keyboard follows if it's among the cards, or nowhere (a picture was closed).
    const a = document.activeElement;
    if (now && calm && (!a || a === document.body || ref.current!.contains(a))) want.current = focus;
    // Moved along with a list that changed: no need to jump after it.
    if (!now || !box.w || (was && same(was, now))) return;
    const el = ref.current!, r = p.rowOf(focus), y = p.top(r);
    if (y < el.scrollTop) el.scrollTop = r ? y - GAP : 0;
    else if (y + p.tall(r) > el.scrollTop + box.h) el.scrollTop = y + p.tall(r) - box.h;
  }, [focus]);
  useEffect(() => {
    if (want.current < 0) return;
    const card = want.current === focus && !document.querySelector('.hz-cover,.hz-viewer') ? ref.current!.querySelector<HTMLElement>(`[data-i="${focus}"]`) : null;
    if (card) card.focus({ preventScroll: true });
    if (card || want.current !== focus) want.current = -1;
  });
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement).closest('input,select,textarea,.hz-cover,.hz-viewer') || document.querySelector('.hz-cover,.hz-viewer') || e.ctrlKey || e.altKey) return;
      const to = (): number | undefined => {
        const r = focus < 0 ? 0 : p.rowOf(focus), page = Math.max(1, Math.floor(box.h / Math.max(1, p.tall(r))));
        switch (e.key) {
          case 'ArrowRight': return focus + 1;
          case 'ArrowLeft': return focus - 1;
          case 'ArrowDown': return above(p, focus, 1, list.length);
          case 'ArrowUp': return above(p, focus, -1, list.length);
          case 'PageDown': return above(p, focus, page, list.length);
          case 'PageUp': return above(p, focus, -page, list.length);
          case 'Home': return 0;
          case 'End': return list.length - 1;
        }
      };
      if (/^(Arrow|Page|Home|End)/.test(e.key) && list.length) { e.preventDefault(); const n = focus < 0 || focus >= list.length ? 0 : Math.max(0, Math.min(list.length - 1, to() ?? focus)); if (n === focus) ref.current!.querySelector<HTMLElement>(`[data-i="${n}"]`)?.focus({ preventScroll: true }); else { want.current = n; setFocus(n); } }
      else if (e.key === ' ' && calm && list[focus] && !(e.target as HTMLElement).closest('button')) { e.preventDefault(); if (list[focus].row) live.current.pick(focus, e.shiftKey); }
      else if (e.key === 'Enter' && focus >= 0 && !(e.target as HTMLElement).closest('button')) live.current.open(focus);
      else if ((e.key === 'i' || e.key === 'I') && list[focus]?.row) live.current.info(focus);
    };
    addEventListener('keydown', key);
    return () => removeEventListener('keydown', key);
  });

  // What plays follows the scrolling a little behind, and what only rushes past never starts.
  const inSight = [box.w && list.length ? rowAt(p, top) : 0, box.w && list.length ? Math.min(p.rows - 1, rowAt(p, top + box.h)) : -1];
  const [span, setSpan] = useState({ from: 0, to: -1 }), set = useRef({ at: 0, y: 0, t: 0 });
  useEffect(() => {
    if (!wall) return;
    const now = performance.now(), s = set.current, fast = Math.abs(top - s.y) / Math.max(1, now - s.t) > 4;
    s.y = top; s.t = now;
    const t = setTimeout(() => { s.at = performance.now(); setSpan({ from: p.first(inSight[0]), to: inSight[1] < 0 ? -1 : p.first(inSight[1] + 1) - 1 }); }, fast ? 140 : Math.max(0, Math.min(110, s.at + 240 - now)));
    return () => clearTimeout(t);
  }, [wall, p, inSight[0], inSight[1]]);
  const go = useSeen() && calm;

  const shown: React.ReactNode[] = [];
  if (box.w && list.length) {
    let films = 0;
    const selecting = picked.size > 0, first = Math.max(0, rowAt(p, top) - 2), last = Math.min(p.rows - 1, rowAt(p, top + box.h) + 2);
    const row = focus >= 0 && focus < list.length ? p.rowOf(focus) : -1, stop = row >= first && row <= last ? focus : p.first(inSight[0]);
    for (let r = first; r <= last; r++) {
      p.cells(r).forEach(([x, w], c) => {
        const i = p.first(r) + c, e = list[i], k = e.row ? 'f' + e.row.id : 'd' + e.folder.id, on = !!e.row && picked.has(e.row.id);
        const as: Live = wall && mode !== 'list' && i >= span.from && i <= span.to ? liveAs(e.row, films) : '';
        if (as === 'film') films++;
        shown.push(mode === 'list'
          ? <Line key={k} {...{ lib, e, i, on, selecting, at }} n={list.length} stop={i === stop} focus={i === focus} acts={live} style={{ transform: `translateY(${p.top(r)}px)` }} />
          : <Card key={k} {...{ lib, e, i, on, selecting, at, x, w }} n={list.length} stop={i === stop} y={p.top(r)} pic={p.pic(r)} sort={sort.by} focus={i === focus} acts={live} live={as} go={go} />);
      });
    }
  }
  return (
    <div className="hz-browse">
      {mode === 'list' && <div className="hz-line hz-line-head">{COLUMNS.map(([k, name]) => k === 'where' ? <span key={k}>{name}</span> : (
        <button key={k} type="button" title={tr('Sort by {what}', { what: lang === 'en' ? SORTS[k].toLowerCase() : SORTS[k] })} aria-pressed={sort.by === k} onClick={() => onSort(k)}>{name}{sort.by === k && <Icon name={sort.desc ? 'downward' : 'up'} size={12} />}</button>))}</div>}
      <div ref={ref} className="hz-scroll" onScroll={(e) => { const t = e.currentTarget.scrollTop; scrolls.set(place, t); setTop(t); }}>
        <div className={cx('hz-space', mode === 'flow' && 'hz-flow')} role="listbox" aria-multiselectable="true" aria-label={tr('Files')} style={{ height: p.height }}>{shown}</div>
      </div>
    </div>
  );
}
