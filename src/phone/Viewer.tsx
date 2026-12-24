// Pictures full screen: swipe for the next one, pinch or double-tap to look closer, pull down to go
// back. Videos are in the same row as covers: once one is in front, Player.tsx plays it on top.
// While a finger moves, only transforms change, and React isn't asked at all.
import { invoke } from '@tauri-apps/api/core';
import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Filmstrip } from '../Filmstrip';
import { fileUrl, label, type Library, type Row } from '../model';
import { grow, settle, still } from '../motion';
import { cx, IconButton } from '../ui';
import { useBack } from './back';
import { Still } from './Still';
import { editable } from '../edit/Editor';
import { tr } from '../words';

const GAP = 16, MOST = 8, EASE = 'transform 220ms cubic-bezier(.2,.8,.2,1)';
type Point = { x: number; y: number };

export function Viewer({ enter, lib, rows, i, setI, film, onClose, favorite, details, edit, del, play, say }: {
  /** From the wall, and not from a video next to it. */ enter: boolean; lib: Library; rows: Row[]; i: number; setI: (i: number) => void; /** The strip of small pictures. */ film: boolean; onClose: (at: Row) => void; favorite: (r: Row) => void; details: (r: Row) => void; edit: (r: Row) => void;
  /** Not there for what came from the PC. */ del: ((r: Row) => void) | null; /** A video that didn't start by itself. */ play: (r: Row) => void; say: (t: unknown) => void;
}) {
  const [bars, setBars] = useState(true), [strip, setStrip] = useState(false);
  const r = rows[i], shell = useRef<HTMLDivElement>(null), belt = useRef<HTMLDivElement>(null), reel = useRef<HTMLDivElement>(null);
  const now = useRef({ i, n: rows.length }); now.current = { i, n: rows.length };
  const close = () => {
    const from = shell.current!.getBoundingClientRect();
    onClose(r);
    if (!strip) requestAnimationFrame(() => requestAnimationFrame(() => grow(r, from, true)));
  };
  useBack(close);
  useLayoutEffect(() => { if (enter) grow(r, shell.current!.getBoundingClientRect()); return settle; }, []);
  useEffect(() => { invoke('phone_bars', { light: false, hidden: !bars }).catch(() => {}); }, [bars]);
  useEffect(() => { if (strip) reel.current?.querySelector(`[data-p="${i}"]`)?.scrollIntoView(); }, [strip]);

  // Zoom and place of the picture in front. `k` 1 is the whole picture.
  const eye = useRef({ k: 1, x: 0, y: 0 });
  const front = () => belt.current?.querySelector<HTMLElement>('[data-at="0"] img');
  const show = (smooth = false) => { const el = front(); if (el) { el.style.transition = smooth && !still() ? EASE : 'none'; el.style.transform = `translate(${eye.current.x}px,${eye.current.y}px) scale(${eye.current.k})`; } };
  /** The picture's edges stay at or past the screen's, as long as it's bigger than that. */
  const keep = () => {
    const e = eye.current, b = shell.current!.getBoundingClientRect(), el = front() as HTMLImageElement | null | undefined;
    const w = el?.naturalWidth || r.w || b.width, h = el?.naturalHeight || r.h || b.height, fit = Math.min(b.width / w, b.height / h);
    const mx = Math.max(0, (w * fit * e.k - b.width) / 2), my = Math.max(0, (h * fit * e.k - b.height) / 2);
    e.x = Math.max(-mx, Math.min(mx, e.x)); e.y = Math.max(-my, Math.min(my, e.y));
  };
  const zoomAt = (k: number, at: Point) => {
    const e = eye.current, b = shell.current!.getBoundingClientRect(), px = at.x - b.left - b.width / 2, py = at.y - b.top - b.height / 2, f = k / e.k;
    e.x = px - (px - e.x) * f; e.y = py - (py - e.y) * f; e.k = k;
  };
  const slideTo = (x: number, y = 0, smooth = false) => { const el = belt.current!; el.style.transition = smooth && !still() ? EASE : 'none'; el.style.transform = `translate(${x}px,${y}px)`; };
  useLayoutEffect(() => { eye.current = { k: 1, x: 0, y: 0 }; if (belt.current) { belt.current.querySelectorAll('img').forEach((el) => { el.style.transition = 'none'; el.style.transform = ''; }); slideTo(0); } }, [i, strip]);

  const going = useRef(false), sliding = useRef(0);
  useEffect(() => () => clearTimeout(sliding.current), []);
  const set = useRef(setI); set.current = setI;
  const go = (by: number) => {
    const { i, n } = now.current, to = i + by;
    if (going.current) return;
    if (to < 0 || to >= n) return slideTo(0, 0, true);
    if (still()) return setI(to);
    going.current = true;
    slideTo(-by * (shell.current!.clientWidth + GAP), 0, true);
    sliding.current = window.setTimeout(() => { going.current = false; set.current(to); }, 215);
  };

  const hands = useRef(new Map<number, Point>()), act = useRef<{ kind: '' | 'side' | 'down' | 'pan' | 'pinch'; at: Point; last: Point; t: number; far: number; moved: boolean } | null>(null);
  const tap = useRef({ t: 0, x: 0, y: 0, timer: 0 });
  useEffect(() => () => clearTimeout(tap.current.timer), []);
  const down = (e: React.PointerEvent) => {
    if (going.current) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    hands.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    const p = { x: e.clientX, y: e.clientY };
    if (hands.current.size === 2) {
      const [a, b] = [...hands.current.values()];
      slideTo(0, 0, true); shell.current!.style.background = '';
      if (r.video) { act.current = null; return; }
      act.current = { kind: 'pinch', at: p, last: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }, t: 0, far: Math.hypot(a.x - b.x, a.y - b.y), moved: true };
    } else if (hands.current.size === 1) act.current = { kind: '', at: p, last: p, t: performance.now(), far: 0, moved: false };
  };
  const move = (e: React.PointerEvent) => {
    const a = act.current;
    if (!a || !hands.current.has(e.pointerId)) return;
    hands.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (a.kind === 'pinch') {
      const [p, q] = [...hands.current.values()];
      if (!q) return;
      const far = Math.hypot(p.x - q.x, p.y - q.y), mid = { x: (p.x + q.x) / 2, y: (p.y + q.y) / 2 };
      zoomAt(Math.max(0.7, Math.min(MOST, eye.current.k * (far / a.far))), mid);
      eye.current.x += mid.x - a.last.x; eye.current.y += mid.y - a.last.y;
      if (eye.current.k > 1) keep();
      a.far = far; a.last = mid;
      return show();
    }
    const dx = e.clientX - a.at.x, dy = e.clientY - a.at.y;
    if (!a.kind) {
      if (Math.hypot(dx, dy) < 8) return;
      a.moved = true;
      a.kind = eye.current.k > 1.01 ? 'pan' : Math.abs(dx) > Math.abs(dy) ? 'side' : dy > 0 ? 'down' : '';
      if (!a.kind) { act.current = null; return; }
    }
    if (a.kind === 'pan') { eye.current.x += e.clientX - a.last.x; eye.current.y += e.clientY - a.last.y; keep(); show(); }
    else if (a.kind === 'side') { const end = (i === 0 && dx > 0) || (i === rows.length - 1 && dx < 0); slideTo(end ? dx / 3 : dx); }
    else { slideTo(dx * 0.4, Math.max(0, dy)); shell.current!.style.background = `rgba(0,0,0,${Math.max(0.2, 1 - Math.max(0, dy) / 500)})`; }
    a.last = { x: e.clientX, y: e.clientY };
  };
  const up = (e: React.PointerEvent) => {
    const a = act.current;
    hands.current.delete(e.pointerId);
    if (!a) return;
    if (a.kind === 'pinch') {
      if (hands.current.size) return;
      act.current = null;
      if (eye.current.k < 1.05) eye.current = { k: 1, x: 0, y: 0 }; else keep();
      return show(true);
    }
    act.current = null;
    const dx = e.clientX - a.at.x, dy = e.clientY - a.at.y, fast = performance.now() - a.t < 250;
    if (a.kind === 'side') return Math.abs(dx) > shell.current!.clientWidth * 0.3 || (fast && Math.abs(dx) > 40) ? go(dx < 0 ? 1 : -1) : slideTo(0, 0, true);
    if (a.kind === 'down') { if (dy > 130 || (fast && dy > 60)) return close(); shell.current!.style.background = ''; return slideTo(0, 0, true); }
    if (a.kind === 'pan' || a.moved || e.type === 'pointercancel') return;
    // One tap shows or hides the bars, two look closer.
    const t = tap.current, at = performance.now();
    if (!r.video && at - t.t < 280 && Math.hypot(e.clientX - t.x, e.clientY - t.y) < 40) {
      clearTimeout(t.timer); t.t = 0;
      if (eye.current.k > 1.01) eye.current = { k: 1, x: 0, y: 0 }; else { zoomAt(2.5, { x: e.clientX, y: e.clientY }); keep(); }
      return show(true);
    }
    tap.current = { t: at, x: e.clientX, y: e.clientY, timer: window.setTimeout(() => setBars((b) => !b), 285) };
  };

  // The page number stays right while scrolling.
  const track = () => { const el = document.elementFromPoint(innerWidth / 2, innerHeight / 2)?.closest<HTMLElement>('[data-p]'); if (el) setI(Number(el.dataset.p)); };
  return (
    <div ref={shell} className={cx('ph-viewer', !bars && 'bare')} role="dialog" aria-label={tr('Image viewer')}>
      {strip ? <div ref={reel} className="ph-reel" onScroll={track} onClick={() => setBars(!bars)}>{rows.map((p, n) => !p.video && <img key={p.id} data-p={n} src={fileUrl(lib, p)} alt="" loading="lazy" style={{ aspectRatio: p.w && p.h ? `${p.w} / ${p.h}` : '3 / 4' }} />)}</div>
        : <div className="ph-stagehand" onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up}><div ref={belt} className="ph-belt">
          {[-1, 0, 1].map((by) => rows[i + by] && <div key={rows[i + by].id} data-at={by} className={cx('ph-one', by === 0 && 'hz-page')} style={{ transform: `translateX(calc(${by * 100}% + ${by * GAP}px))` }}><Still lib={lib} r={rows[i + by]} play={by === 0 ? () => play(rows[i]) : undefined} /></div>)}</div></div>}
      <div className="ph-vbar top"><IconButton icon="back" label={tr('Back')} onClick={close} /><span>{label(r)}</span><em>{(i + 1).toLocaleString()} / {rows.length.toLocaleString()}</em></div>
      <div className="ph-vbar low">
        {film && !strip && rows.length > 1 && <Filmstrip {...{ lib, rows }} at={i} go={setI} />}<div className="ph-vacts">
        <IconButton icon={r.fav ? 'heart-on' : 'heart'} label={r.fav ? tr('Remove from favorites') : tr('Add to favorites')} active={r.fav} onClick={() => favorite(r)} />
        <IconButton icon="plus" label={tr('Add one to the O-count')} onClick={() => invoke('count_o', { item: r.item, up: true }).then(() => say(tr('Counted')), say)} />
        {rows.some((x) => x !== r && !x.video) && !r.video && <IconButton icon={strip ? 'image' : 'list'} label={strip ? tr('One page at a time') : tr('Scroll all pages')} onClick={() => setStrip(!strip)} />}
        {!strip && editable(r, true) && <IconButton icon="pen" label={tr('Edit')} onClick={() => edit(r)} />}
        {del && <IconButton icon="trash" label={tr('Delete')} onClick={() => del(r)} />}
        <IconButton icon="info" label={tr('Details')} onClick={() => details(r)} /></div></div>
    </div>
  );
}
