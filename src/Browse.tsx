// The grid and the list. Only the rows on screen exist in the page, so 100 files and 100,000 files
// scroll the same.
import React, { memo, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { bytes, clock, coverUrl, date, label, many, mediaUrl, quality, SORTS, type Entry, type Library, type Sort, type SortKey } from './model';
import { cx, Icon } from './ui';

export type Acts = { open: (i: number) => void; tap: (i: number, x: number, y: number) => void; drag: (i: number) => void; info: (i: number) => void; menu: (i: number, x: number, y: number) => void; pick: (i: number, range: boolean) => void };

/** Ctrl or Shift selects; once something is selected, so does a plain click. */
const click = (acts: Acts, i: number, e: Entry, selecting: boolean) => (ev: React.MouseEvent) => (e.row && (ev.ctrlKey || ev.shiftKey || selecting) ? acts.pick(i, ev.shiftKey) : acts.tap(i, ev.clientX, ev.clientY));
/** Dragging a file carries it out of Hizou, into a chat or a folder. */
const drag = (acts: React.MutableRefObject<Acts>, i: number) => (ev: React.DragEvent) => { ev.preventDefault(); acts.current.drag(i); };

const Card = memo(function Card({ lib, e, i, focus, on, selecting, sort, acts, style, pic }: {
  lib: Library; e: Entry; i: number; focus: boolean; on: boolean; selecting: boolean; sort: SortKey; acts: React.MutableRefObject<Acts>; style: React.CSSProperties; pic: number;
}) {
  const [hover, setHover] = useState(false);
  const timer = useRef(0);
  useEffect(() => () => clearTimeout(timer.current), []);
  const r = e.row ?? e.folder.cover;
  const src = r && coverUrl(lib, r);
  const x = e.row ?? e.folder;
  const when = sort === 'created' ? x.created : sort === 'added' ? x.added : sort === 'played' ? x.played : x.modified;
  const fact = sort === 'size' ? bytes(x.size) : sort === 'o' ? `O ${x.o.toLocaleString()}` : sort === 'plays' ? many(x.plays, 'play') : date(when) || 'Not played';
  const sub = e.folder
    ? [e.folder.videos && many(e.folder.videos, 'video'), e.folder.images && many(e.folder.images, 'image')].filter(Boolean).join(', ')
    : [fact, e.row.plays > 0 && sort !== 'plays' && many(e.row.plays, 'play'), e.row.o > 0 && sort !== 'o' && `O ${e.row.o}`].filter(Boolean).join(' · ');
  return (
    <div className={cx('hz-card', focus && 'hz-focus', on && 'hz-on', e.folder && 'hz-card-folder')} style={style} data-i={i} data-file={e.row?.id} role="button" aria-label={e.folder ? e.folder.name : label(e.row)} aria-pressed={selecting ? on : undefined}
      draggable={!!e.row} onDragStart={drag(acts, i)} onClick={(ev) => click(acts.current, i, e, selecting)(ev)} onContextMenu={(ev) => { ev.preventDefault(); acts.current.menu(i, ev.clientX, ev.clientY); }}
      onMouseEnter={() => { if (e.row && e.row.media & 2) timer.current = window.setTimeout(() => setHover(true), 120); }}
      onMouseLeave={() => { clearTimeout(timer.current); setHover(false); }}>
      <div className="hz-pic" style={{ height: pic }}>
        {src ? <img src={src} alt="" decoding="async" draggable={false} /> : <Icon name={e.folder ? 'folder' : e.row.video ? 'film' : 'image'} size={32} />}
        {hover && e.row && <video src={mediaUrl(`preview/${e.row.item}.mp4`)} autoPlay muted loop playsInline />}
        {e.folder && <span className="hz-badge hz-badge-folder"><Icon name="folder" size={14} /></span>}
        {e.row?.video && <span className="hz-badge">{[quality(e.row), e.row.dur > 0 && clock(e.row.dur)].filter(Boolean).join('  ')}</span>}
        {e.row?.fav && <span className="hz-fav"><Icon name="heart-on" size={16} /></span>}
        {e.row && e.row.resume > 5 && e.row.dur > 0 && <span className="hz-left"><i style={{ width: `${Math.min(100, (e.row.resume / e.row.dur) * 100)}%` }} /></span>}
        {e.row && <button type="button" className={cx('hz-tick', (on || selecting) && 'hz-tick-on')} tabIndex={-1} aria-label="Select" title="Select" onClick={(ev) => { ev.stopPropagation(); acts.current.pick(i, ev.shiftKey); }}>{on && <Icon name="check" size={16} />}</button>}
        {e.row && <button type="button" className="hz-more" tabIndex={-1} aria-label="Details" title="Details" onClick={(ev) => { ev.stopPropagation(); acts.current.info(i); }}><Icon name="info" /></button>}
      </div>
      <div className="hz-name" title={e.folder ? e.folder.name : e.row.name}>{e.folder ? e.folder.name : label(e.row)}</div>
      <div className="hz-sub">{sub}</div>
    </div>
  );
});

const COLUMNS: Array<[SortKey | 'where', string]> = [['name', 'Name'], ['where', 'Folder'], ['modified', 'Modified'], ['created', 'Created'], ['added', 'Added'], ['dur', 'Length'], ['size', 'Size'], ['plays', 'Plays'], ['o', 'O'], ['played', 'Last played']];

const Line = memo(function Line({ lib, e, i, focus, on, selecting, acts, style }: { lib: Library; e: Entry; i: number; focus: boolean; on: boolean; selecting: boolean; acts: React.MutableRefObject<Acts>; style: React.CSSProperties }) {
  const x = e.row ?? e.folder, r = e.row ?? e.folder.cover, src = r && coverUrl(lib, r);
  return (
    <div className={cx('hz-line', focus && 'hz-focus', on && 'hz-on')} style={style} data-i={i} role="button" draggable={!!e.row} onDragStart={drag(acts, i)} onClick={(ev) => click(acts.current, i, e, selecting)(ev)}
      onContextMenu={(ev) => { ev.preventDefault(); acts.current.menu(i, ev.clientX, ev.clientY); }}>
      <span className="hz-line-name"><span className="hz-mini">{e.folder ? <Icon name="folder" /> : src && <img src={src} alt="" decoding="async" draggable={false} />}</span><b>{e.folder ? e.folder.name : label(e.row)}</b></span>
      <span>{e.row ? lib.folders.get(e.row.folder)?.name : many(e.folder.videos + e.folder.images, 'file')}</span>
      <span>{date(x.modified)}</span><span>{date(x.created)}</span><span>{date(x.added)}</span><span>{x.dur > 0 && clock(x.dur)}</span><span>{bytes(x.size)}</span>
      <span>{x.plays || ''}</span><span>{x.o || ''}</span><span>{date(x.played)}</span>
    </div>
  );
});

const GAP = 16, CAPTION = 46, LINE = 44;
const scrolls = new Map<string, number>();

export function Browse({ lib, list, place, size, mode, sort, onSort, acts, focus, setFocus, picked }: {
  lib: Library; list: Entry[]; place: string; size: number; mode: 'grid' | 'list'; sort: Sort; onSort: (by: SortKey) => void;
  acts: Acts; focus: number; setFocus: (i: number) => void; picked: Set<number>;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ w: 0, h: 0 });
  const [top, setTop] = useState(0);
  const live = useRef(acts);
  live.current = acts;

  useLayoutEffect(() => {
    const el = ref.current!;
    const see = new ResizeObserver(() => setBox({ w: el.clientWidth, h: el.clientHeight }));
    see.observe(el);
    return () => see.disconnect();
  }, []);
  // Going back to a place returns to where you were in it.
  useLayoutEffect(() => { const t = scrolls.get(place) ?? 0; ref.current!.scrollTop = t; setTop(ref.current!.scrollTop); }, [place, mode, box.w > 0]);

  const grid = mode === 'grid';
  const inner = box.w - GAP * 2;
  const cols = grid ? Math.max(1, Math.floor((inner + GAP) / (size + GAP))) : 1;
  const w = grid ? Math.floor((inner - GAP * (cols - 1)) / cols) : inner;
  const tall = list.length > 0 && list.reduce((n, e) => n + (e.row ? (e.row.video ? 1 : -1) : e.folder.videos >= e.folder.images ? 1 : -1), 0) < 0;
  const pic = Math.round(w * (tall ? 4 / 3 : 9 / 16));
  const rowH = grid ? pic + CAPTION + GAP : LINE;
  const rows = Math.ceil(list.length / cols);
  const head = grid ? GAP : 0;
  const first = Math.max(0, Math.floor((top - head) / rowH) - 2);
  const last = Math.min(rows, Math.ceil((top + box.h) / rowH) + 2);

  // When the columns change (details opening, a new size), what you were looking at stays where it was.
  const was = useRef({ cols, rowH, head });
  useLayoutEffect(() => {
    const el = ref.current!, o = was.current;
    was.current = { cols, rowH, head };
    if (!box.w || o.head !== head || o.rowH <= 0 || (o.cols === cols && o.rowH === rowH)) return;
    const y = (i: number, s: typeof o) => s.head + Math.floor(i / s.cols) * s.rowH;
    const seen = focus >= 0 && y(focus, o) + o.rowH > el.scrollTop && y(focus, o) < el.scrollTop + box.h;
    const i = seen ? focus : Math.max(0, Math.round((el.scrollTop - o.head) / o.rowH)) * o.cols;
    el.scrollTop += y(i, was.current) - y(i, o);
    setTop(el.scrollTop);
  }, [cols, rowH]);

  useEffect(() => {
    if (focus < 0 || !box.w) return;
    const el = ref.current!, y = head + Math.floor(focus / cols) * rowH;
    if (y < el.scrollTop) el.scrollTop = y - head;
    else if (y + rowH > el.scrollTop + box.h) el.scrollTop = y + rowH - box.h;
  }, [focus]);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement).closest('input,select,textarea,.hz-cover,.hz-viewer') || document.querySelector('.hz-cover,.hz-viewer') || e.ctrlKey || e.altKey) return;
      const page = cols * Math.max(1, Math.floor(box.h / rowH));
      const by = ({ ArrowRight: 1, ArrowLeft: -1, ArrowDown: cols, ArrowUp: -cols, PageDown: page, PageUp: -page, Home: -1e9, End: 1e9 } as Record<string, number>)[e.key];
      if (by && list.length) { e.preventDefault(); setFocus(focus < 0 ? 0 : Math.max(0, Math.min(list.length - 1, focus + by))); }
      else if (e.key === 'Enter' && focus >= 0 && !(e.target as HTMLElement).closest('button')) live.current.open(focus);
      else if ((e.key === 'i' || e.key === 'I') && list[focus]?.row) live.current.info(focus);
    };
    addEventListener('keydown', key);
    return () => removeEventListener('keydown', key);
  });

  const shown: React.ReactNode[] = [];
  if (box.w) {
    for (let i = first * cols; i < Math.min(list.length, last * cols); i++) {
      const e = list[i], k = e.row ? 'f' + e.row.id : 'd' + e.folder.id;
      const y = head + Math.floor(i / cols) * rowH;
      const on = !!e.row && picked.has(e.row.id), selecting = picked.size > 0;
      shown.push(grid
        ? <Card key={k} {...{ lib, e, i, pic, on, selecting }} sort={sort.by} focus={i === focus} acts={live} style={{ transform: `translate(${GAP + (i % cols) * (w + GAP)}px,${y}px)`, width: w }} />
        : <Line key={k} {...{ lib, e, i, on, selecting }} focus={i === focus} acts={live} style={{ transform: `translateY(${y}px)` }} />);
    }
  }
  return (
    <div className="hz-browse">
      {!grid && <div className="hz-line hz-line-head">{COLUMNS.map(([k, name]) => k === 'where' ? <span key={k}>{name}</span> : (
        <button key={k} type="button" title={`Sort by ${SORTS[k].toLowerCase()}`} aria-pressed={sort.by === k} onClick={() => onSort(k)}>{name}{sort.by === k && <Icon name={sort.desc ? 'downward' : 'up'} size={12} />}</button>))}</div>}
      <div ref={ref} className="hz-scroll" onScroll={(e) => { const t = e.currentTarget.scrollTop; scrolls.set(place, t); setTop(t); }}>
        <div className="hz-space" style={{ height: rows * rowH + head }}>{shown}</div>
      </div>
    </div>
  );
}
