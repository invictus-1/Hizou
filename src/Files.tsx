// What you can do with files: compare pictures, move and delete. Plus zooming, which the viewer uses too.
import { invoke } from '@tauri-apps/api/core';
import { open as pickFolder } from '@tauri-apps/plugin-dialog';
import React, { useEffect, useMemo, useRef, useState } from 'react';
import { bytes, dateTime, fileUrl, label, type Library, type Row } from './model';
import type { Say } from './Panels';
import { Button, cx, Dialog, Icon, IconButton, useOver } from './ui';
import { sentences, tr, trn } from './words';

/* ---------- zooming ---------- */
// The place is kept as a part of the box, so pictures of different sizes stay on the same spot.
type Spot = { k: number; x: number; y: number };
const FIT: Spot = { k: 1, x: 0, y: 0 };

/** The wheel zooms where the mouse is, dragging moves, a double-click goes back. */
export function useZoom() {
  const [at, setAt] = useState(FIT);
  const held = useRef<{ x: number; y: number; moved: boolean } | null>(null);
  const keep = (s: Spot): Spot => { const m = (s.k - 1) / 2 + 0.0001; return s.k <= 1.001 ? FIT : { k: s.k, x: Math.max(-m, Math.min(m, s.x)), y: Math.max(-m, Math.min(m, s.y)) }; };
  const wheel = (e: React.WheelEvent) => {
    const b = e.currentTarget.getBoundingClientRect(), px = (e.clientX - b.left) / b.width - 0.5, py = (e.clientY - b.top) / b.height - 0.5;
    setAt((s) => { const k = Math.max(1, Math.min(40, s.k * Math.exp(-e.deltaY / 400))), f = k / s.k; return keep({ k, x: px - (px - s.x) * f, y: py - (py - s.y) * f }); });
  };
  const hand = {
    onPointerDown: (e: React.PointerEvent) => { if (e.button === 0 && at.k > 1) { held.current = { x: e.clientX, y: e.clientY, moved: false }; e.currentTarget.setPointerCapture(e.pointerId); } },
    onPointerMove: (e: React.PointerEvent) => {
      const h = held.current;
      if (!h) return;
      const b = e.currentTarget.getBoundingClientRect(), dx = (e.clientX - h.x) / b.width, dy = (e.clientY - h.y) / b.height;
      h.moved = h.moved || Math.abs(dx) + Math.abs(dy) > 0.003; h.x = e.clientX; h.y = e.clientY;
      setAt((s) => keep({ ...s, x: s.x + dx, y: s.y + dy }));
    },
    onPointerUp: () => { held.current = null; },
  };
  const style: React.CSSProperties = { transform: `translate(${at.x * 100}%, ${at.y * 100}%) scale(${at.k})`, imageRendering: at.k > 8 ? 'pixelated' : undefined };
  return { at, wheel, hand, style, reset: () => setAt(FIT) };
}

/* ---------- comparing ---------- */
export function Compare({ lib, rows, onClose, drop, fav }: { lib: Library; rows: Row[]; onClose: () => void; drop: (r: Row) => void; fav: (r: Row) => void }) {
  const zoom = useZoom();
  const [split, setSplit] = useState(false);
  const [cut, setCut] = useState(50);
  const box = useRef<HTMLDivElement>(null), shell = useRef<HTMLDivElement>(null);
  useOver(shell);
  const sliding = split && rows.length === 2;
  const most = Math.max(...rows.map((r) => r.w * r.h)), heaviest = Math.max(...rows.map((r) => r.size));
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (document.querySelector('.hz-cover')) return;
      if (e.key === 'Escape' || e.key === 'Backspace') onClose();
      else if (e.key === 's' || e.key === 'S') setSplit((s) => !s);
      else if (e.key === '0') zoom.reset();
    };
    addEventListener('keydown', key);
    return () => removeEventListener('keydown', key);
  });
  const slide = (e: React.PointerEvent) => { if (e.buttons & 1) { const b = box.current!.getBoundingClientRect(); setCut(Math.max(0, Math.min(100, ((e.clientX - b.left) / b.width) * 100))); } };
  const facts = (r: Row) => (
    <div className="hz-cmp-facts"><b title={r.name}>{label(r)}</b>
      <span className={cx(r.w * r.h === most && rows.some((x) => x.w * x.h < most) && 'best')}>{r.w ? `${r.w} × ${r.h}` : ''}</span>
      <span className={cx(r.size === heaviest && rows.some((x) => x.size < heaviest) && 'best')}>{bytes(r.size)}</span><span>{r.name.split('.').pop()?.toUpperCase()}</span><span title={tr('Modified')}>{dateTime(r.modified)}</span>
      <i /><IconButton icon={r.fav ? 'heart-on' : 'heart'} label={r.fav ? tr('Remove from favorites') : tr('Add to favorites')} onClick={() => fav(r)} /><IconButton icon="trash" label={tr('Delete {name}', { name: label(r) })} onClick={() => drop(r)} /></div>
  );
  return (
    <div ref={shell} tabIndex={-1} className="hz-viewer hz-cmp" role="dialog" aria-label={tr('Compare images')}>
      <div className="hz-viewer-bar"><IconButton icon="back" label={tr('Back (Esc)')} onClick={onClose} /><span className="hz-viewer-name">{tr('Compare')}</span>
        <span className="hz-viewer-n">{Math.round(zoom.at.k * 100)}%</span>
        {zoom.at.k > 1 && <IconButton icon="undo" label={tr('Fit again (0)')} onClick={zoom.reset} />}
        {rows.length === 2 && <IconButton icon={split ? 'columns' : 'split'} label={split ? tr('Side by side (S)') : tr('Slider (S)')} onClick={() => setSplit(!split)} />}</div>
      {sliding
        ? <><div ref={box} className="hz-cmp-pane" onWheel={zoom.wheel} onDoubleClick={zoom.reset} {...zoom.hand}>
            <div className="hz-cmp-half" style={{ clipPath: `inset(0 0 0 ${cut}%)` }}><img src={fileUrl(lib, rows[1])} alt="" draggable={false} style={zoom.style} /></div>
            <div className="hz-cmp-half" style={{ clipPath: `inset(0 ${100 - cut}% 0 0)` }}><img src={fileUrl(lib, rows[0])} alt="" draggable={false} style={zoom.style} /></div>
            <div className="hz-cmp-bar" style={{ left: `${cut}%` }} role="slider" tabIndex={0} aria-label={tr('Where the pictures meet')} aria-valuenow={Math.round(cut)}
              onKeyDown={(e) => { if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') setCut((c) => Math.max(0, Math.min(100, c + (e.key === 'ArrowLeft' ? -2 : 2)))); }}
              onPointerDown={(e) => { e.stopPropagation(); e.currentTarget.setPointerCapture(e.pointerId); }} onPointerMove={(e) => { e.stopPropagation(); slide(e); }} onDoubleClick={(e) => { e.stopPropagation(); setCut(50); }}><i /></div>
          </div><div className="hz-cmp-two">{rows.map((r) => <div key={r.id}>{facts(r)}</div>)}</div></>
        : <div className="hz-cmp-grid" data-n={rows.length}>{rows.map((r) => <div key={r.id} className="hz-cmp-one">
            <div className="hz-cmp-pane" onWheel={zoom.wheel} onDoubleClick={zoom.reset} {...zoom.hand}><img src={fileUrl(lib, r)} alt={label(r)} draggable={false} style={zoom.style} /></div>{facts(r)}</div>)}</div>}
    </div>
  );
}

/* ---------- moving and deleting ---------- */
type Done = { done: number; failed: number };
const result = (d: Done, what: string) => sentences(what, d.failed > 0 && trn("{n} files couldn't be, and are still there.", d.failed));

export function MoveTo({ lib, rows, onClose, after, say }: { lib: Library; rows: Row[]; onClose: () => void; after: () => void; say: Say }) {
  const [q, setQ] = useState('');
  const [busy, setBusy] = useState(false);
  const here = new Set(rows.map((r) => r.folder));
  const found = useMemo(() => {
    const words = q.toLowerCase().split(/\s+/).filter(Boolean);
    return [...lib.folders.values()].filter((f) => !f.safe && words.every((w) => f.path.toLowerCase().includes(w)) && !(here.size === 1 && here.has(f.id)))
      .sort((a, b) => Number(b.name.toLowerCase().startsWith(q.toLowerCase())) - Number(a.name.toLowerCase().startsWith(q.toLowerCase())) || a.path.localeCompare(b.path)).slice(0, 60);
  }, [q, lib.folders]);
  const go = (to: string) => { setBusy(true); invoke<Done>('move_files', { files: rows.map((r) => r.id), to }).then((d) => { onClose(); after(); say(result(d, trn('Moved {n} files.', d.done))); }, (e) => { setBusy(false); say(e); }); };
  const other = async () => { const to = await pickFolder({ directory: true, title: tr('Move to||title of a window for choosing a folder') }); if (typeof to === 'string') go(to); };
  return (
    <Dialog title={trn('Move {n} files to', rows.length)} onClose={onClose}><form className="hz-move" onSubmit={(e) => { e.preventDefault(); if (found[0] && q.trim() && !busy) go(found[0].path); }}>
      <input className="hz-input" value={q} autoFocus spellCheck={false} placeholder={tr('Find a folder')} aria-label={tr('Find a folder')} onChange={(e) => setQ(e.target.value)} />
      <div className="hz-move-list">{found.map((f) => <button key={f.id} type="button" disabled={busy} title={f.path} onClick={() => go(f.path)}><Icon name="folder" /><b>{f.name}</b><span>{f.path}</span></button>)}{!found.length && <p>{q ? tr('No folder in your library has that name.') : tr('Choose one with the button below.')}</p>}</div>
      <div className="hz-row"><Button disabled={busy} onClick={other}>{tr('Another folder…')}</Button><Button variant="ghost" onClick={onClose}>{tr('Cancel')}</Button></div></form></Dialog>
  );
}

export function Delete({ rows, onClose, after, say }: { rows: Row[]; onClose: () => void; after: () => void; say: Say }) {
  const [busy, setBusy] = useState(false);
  const inVault = rows.filter((r) => r.sealed === 2).length, n = rows.length, size = bytes(rows.reduce((n, r) => n + r.size, 0));
  const go = () => { setBusy(true); invoke<Done>('delete_files', { files: rows.map((r) => r.id) }).then((d) => { onClose(); after(); say(result(d, inVault ? trn('Deleted: {n} files.', d.done) : trn('Put in the Recycle Bin: {n} files.', d.done))); }, (e) => { setBusy(false); say(e); }); };
  return (
    <Dialog title={rows.length === 1 ? tr('Delete {name}?', { name: rows[0].name }) : trn('Delete {n} files?', rows.length)} onClose={onClose}><form onSubmit={(e) => { e.preventDefault(); if (!busy) go(); }}>
      <p>{sentences(inVault === n ? trn("They go to the vault's bin, which keeps them for 30 days ({size}).", n, { size })
        : inVault ? trn("They go to the Recycle Bin, or to the vault's own bin for 30 days if they're only in Hizou ({size}).", n, { size }) : trn('They go to the Recycle Bin ({size}).', n, { size }),
        trn('Plays, counts and tags are kept, and come back if you restore them.', n))}</p>
      <div className="hz-row"><Button variant="danger" type="submit" disabled={busy}>{tr('Delete')}</Button><Button autoFocus onClick={onClose}>{tr('Keep')}</Button></div></form></Dialog>
  );
}
