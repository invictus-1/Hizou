// Details, the image viewer, stats, settings and the first-run screen.
import { Filmstrip } from './Filmstrip';
import { useZoom } from './Files';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open as pickFolder } from '@tauri-apps/plugin-dialog';
import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { bytes, clock, coverUrl, dateTime, fileUrl, inVault, label, many, mediaUrl, quality, shownPath, WORDS, type Library, type Row, type Tag } from './model';
import { grow, settle } from './motion';
import { Problems } from './Problems';
import { TagBox } from './Tags';
import { Vault } from './Vault';
import type { VaultJob } from './vaultText';
import { stored } from './Store';
import { Button, cx, Dialog, Icon, IconButton, Pick, Ticker, useSaved } from './ui';
import { editable } from './edit/Editor';
import { SURPRISE, WORLDS } from './worlds';

export type Say = (text: unknown) => void;

/* ---------- Details ---------- */
type Info = {
  path: string; plays: number[]; os: Array<number | null>; markers: Array<{ id: number; title: string; at: number }>; urls: string[]; copies: string[];
  /** id, how sure the tagger is (none if chosen by hand), and for videos the best moment */
  tags: Array<[number, number | null, number | null]>;
  info: { vcodec: string | null; acodec: string | null; fps: number | null; bitrate: number | null; details: string | null; date: string | null };
};
export type Shot = { t: number; x: number; y: number; w: number; h: number };

/** The little pictures from all through a video, and where each is on their one big sheet. */
export const sheetOf = (item: number, at: number) => mediaUrl(`sprite/${item}.jpg?${at}`);
export const shotsOf = (item: number, at: number): Promise<Shot[]> => fetch(mediaUrl(`sprite/${item}.vtt?${at}`)).then((r) => r.text()).then((t) => [...t.matchAll(/(\d+):(\d+):([\d.]+) -->.*\r?\n.*#xywh=(\d+),(\d+),(\d+),(\d+)/g)]
  .map((m) => ({ t: +m[1] * 3600 + +m[2] * 60 + +m[3], x: +m[4], y: +m[5], w: +m[6], h: +m[7] })));

function Scenes({ item, at, play }: { item: number; at: number; play: (at: number) => void }) {
  const [shots, setShots] = useState<Shot[]>([]);
  useEffect(() => {
    let on = true;
    setShots([]);
    shotsOf(item, at).then((all) => {
      const n = Math.min(12, all.length);
      if (on) setShots(Array.from({ length: n }, (_, i) => all[Math.floor(((i + 0.5) * all.length) / n)]));
    }).catch(() => {});
    return () => { on = false; };
  }, [item, at]);
  if (!shots.length) return null;
  return (
    <section><h3>Jump to</h3><div className="hz-shots">{shots.map((s, i) => {
      const k = 78 / s.w;
      return (
        <button key={i} type="button" title={`Play from ${clock(s.t)}`} onClick={() => play(s.t)} style={{ height: Math.min(78, s.h * k) }}>
          <i style={{ width: s.w, height: s.h, transform: `scale(${k})`, backgroundImage: `url(${sheetOf(item, at)})`, backgroundPosition: `-${s.x}px -${s.y}px` }} />
        </button>);
    })}</div></section>
  );
}

function ItemTags({ lib, row, info, play, tag, go }: { lib: Library; row: Row; info: Info; play: (at: number) => void; tag: (name: string, on: boolean) => void; go: (id: number) => void }) {
  const [text, setText] = useState('');
  const [all, setAll] = useState(false);
  useEffect(() => { setText(''); setAll(false); }, [row.id]);
  const list = info.tags.flatMap(([id, score, at]) => { const t = lib.tagById.get(id); return t ? [{ t, score, at }] : []; });
  const rank = (x: { t: Tag; score: number | null }) => (x.t.kind === 1 ? 4 : 0) + (x.score ?? 2);
  list.sort((a, b) => rank(b) - rank(a));
  return (
    <section><h3>Tags</h3><div className="hz-tags">
      {(all ? list : list.slice(0, 24)).map(({ t, score, at }) => (
        <span key={t.id} className={cx('hz-tag', score == null ? 'hz-tag-mine' : t.kind === 1 && 'hz-tag-who')}>
          <button type="button" title={`Show everything tagged ${t.name}`} onClick={() => go(t.id)}>{t.name}</button>
          {row.video && at != null && <button type="button" className="hz-tag-at" title={`Play from ${clock(at)}`} onClick={() => play(Math.max(0, at - 2))}>{clock(at)}</button>}
          <button type="button" className="hz-tag-x" aria-label={`Remove ${t.name}`} title="Remove" onClick={() => tag(t.name, false)}><Icon name="close" size={12} /></button>
        </span>))}
      {!all && list.length > 24 && <button type="button" onClick={() => setAll(true)}>{list.length - 24} more</button>}
    </div>
      <TagBox className="hz-input" list={lib.tags} value={text} onChange={setText} fresh label="Add a tag" placeholder="Add a tag" onPick={(name) => { tag(name, true); setText(''); }} /></section>
  );
}

export function Details({ lib, row, onClose, play, tagItems, favorite, like, go, say, phone, edit, cut, edited, rename }: {
  /** Only for what's in the vault's own folders. */ rename?: (r: Row) => void;
  /** Without what only a PC can do. */ phone?: boolean;
  /** Opens the editor. */ edit?: (r: Row) => void; /** The same for a video. */ cut?: (r: Row) => void; /** After an earlier version came back. */ edited?: () => void;
  favorite: (r: Row) => void; like: (r: Row) => void;
  lib: Library; row: Row; onClose: () => void; play: (from?: number) => void; tagItems: (items: number[], name: string, on: boolean) => Promise<unknown>; go: (tag: number) => void; say: Say;
}) {
  const [d, setD] = useState<Info | null>(null);
  const [title, setTitle] = useState('');
  const [turn, setTurn] = useState(0);
  useEffect(() => { let on = true; invoke<Info>('details', { file: row.id }).then((v) => on && setD(v), say); return () => { on = false; }; }, [row, turn, lib.at]);
  useEffect(() => setTitle(row.title ?? ''), [row.id, row.title]);
  const src = coverUrl(lib, row);
  const facts: Array<[string, React.ReactNode]> = [
    ['Modified', dateTime(row.modified)], ['Created', dateTime(row.created)], ['Added', dateTime(row.added)], ['Size', bytes(row.size)],
    ...(row.sealed && !phone ? [['Kept as', row.sealed === 2 ? 'Only in Hizou, encrypted' : 'A file and an encrypted copy'] as [string, string]] : []),
    ...(row.w ? [['Picture', `${row.w} × ${row.h}${quality(row) && ` (${quality(row)})`}`] as [string, string]] : []),
    ...(row.video ? [['Length', clock(row.dur)], ['Format', [d?.info.vcodec, d?.info.acodec, d?.info.fps && `${Math.round(d.info.fps * 100) / 100} fps`].filter(Boolean).join(', ')], ['Watched', clock(row.watched)]] as Array<[string, string]> : []),
  ];
  return (
    <aside className="hz-details" aria-label="Details">
      <div className="hz-details-head"><b>Details</b><IconButton icon="close" label="Close details" onClick={onClose} /></div>
      <div className="hz-details-body">
        {src && <button type="button" className="hz-art" onClick={() => play()} aria-label={row.video ? 'Play' : 'Open'}><img src={src} alt="" /></button>}
        <input className="hz-input hz-title" aria-label="Title" value={title} placeholder={label({ ...row, title: null })} onChange={(e) => setTitle(e.target.value)}
          onBlur={() => { if (title.trim() !== (row.title ?? '')) invoke('set_title', { item: row.item, title }).catch(say); }} onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); }} />
        <div className="hz-row">
          <Button variant="primary" icon="play" onClick={() => play()}>{!row.video ? 'Open' : row.resume > 5 ? `Resume ${clock(row.resume)}` : 'Play'}</Button>
          <IconButton icon={row.fav ? 'heart-on' : 'heart'} label={row.fav ? 'Remove from favorites' : 'Add to favorites'} active={row.fav} onClick={() => favorite(row)} />
          <IconButton icon="spark" label="More like this" onClick={() => like(row)} />
          {edit && editable(row, phone) && <IconButton icon="pen" label="Edit" onClick={() => edit(row)} />}
          {cut && row.video && !row.missing && <IconButton icon="cut" label="Trim and cut" onClick={() => cut(row)} />}
          {rename && stored(lib, row) && !row.missing && <IconButton icon="text" label="Rename" onClick={() => rename(row)} />}
          {!phone && row.video && row.sealed < 2 && <IconButton icon="external" label="Open in Dōga (plays there aren't counted)" onClick={() => invoke('open_doga', { file: row.id }).catch(say)} />}
          {phone && row.sealed > 0 && <IconButton icon="copy" label="Save an ordinary copy in Download" onClick={() => invoke('vault_export', { files: [row.id], to: '/storage/emulated/0/Download' }).catch(say)} />}
          {!phone && row.sealed < 2 && <IconButton icon="folder" label="Show in File Explorer" onClick={() => invoke('show_in_folder', { file: row.id }).catch(say)} />}
        </div>
        <div className="hz-counts">
          <div><Ticker key={row.id} n={row.plays} /><span>{row.plays === 1 ? 'play' : 'plays'}</span></div>
          <div><Ticker key={row.id} n={row.o} /><span>O-count</span></div>
          <IconButton icon="undo" label="Take back the last one counted in Hizou" onClick={() => invoke('count_o', { item: row.item, up: false }).catch(say)} />
          <IconButton icon="plus" label="Add one to the O-count" onClick={() => invoke('count_o', { item: row.item, up: true }).catch(say)} />
        </div>
        {row.video && !!(row.media & 4) && <Scenes item={row.item} at={row.modified} play={play} />}
        {!!d?.markers.length && <section><h3>Markers</h3>{d.markers.map((m) => <button key={m.id} type="button" className="hz-mark" onClick={() => play(m.at)}><span>{clock(m.at)}</span>{m.title}</button>)}</section>}
        {d && <ItemTags {...{ lib, row, play, go }} info={d} tag={(name, on) => tagItems([row.item], name, on).then(() => setTurn((n) => n + 1))} />}
        <section><h3>File</h3><dl>{facts.map(([k, v]) => <React.Fragment key={k}><dt>{k}</dt><dd>{v}</dd></React.Fragment>)}</dl>
          <p className="hz-path">{d && shownPath(d.path)}</p>{d?.copies.map((c) => <p key={c} className="hz-path">Also at {shownPath(c)}</p>)}</section>
        {!row.video && edited && <Older key={`${row.id}-${row.modified}`} row={row} phone={phone} edited={edited} say={say} />}
        {d?.info.details && <section><h3>Notes</h3><p>{d.info.details}</p></section>}
        {!!d?.urls.length && <section><h3>Links</h3>{d.urls.map((u) => <p key={u} className="hz-path">{u}</p>)}</section>}
        {!!d?.plays.length && <section><h3>Played</h3>{d.plays.slice(0, 20).map((t, i) => <p key={i} className="hz-when">{dateTime(t)}</p>)}{d.plays.length > 20 && <p className="hz-when">and {d.plays.length - 20} more</p>}</section>}
      </div>
    </aside>
  );
}

/** The picture as it was before it was edited, for 30 days. Bringing one back keeps the one it replaces. */
function Older({ row, phone, edited, say }: { row: Row; phone?: boolean; edited: () => void; say: Say }) {
  const [list, setList] = useState<Array<{ key: string; at: number; url: string }>>([]);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let on = true;
    const urls: string[] = [];
    (async () => {
      const found = await invoke<Array<{ key: string; at: number; ext: string }>>('edit_older', { id: row.id });
      const out = [];
      for (const o of found.slice(0, phone ? 6 : 12)) {
        const buf = await invoke<ArrayBuffer>('edit_older_picture', { id: row.id, key: o.key }).catch(() => null);
        if (!on) return;
        const url = buf ? URL.createObjectURL(new Blob([buf])) : '';
        if (url) urls.push(url);
        out.push({ key: o.key, at: o.at, url });
      }
      if (on) setList(out);
    })().catch(() => {});
    return () => { on = false; urls.forEach((u) => URL.revokeObjectURL(u)); };
  }, []);
  if (!list.length) return null;
  const back = (key: string) => {
    setBusy(true);
    invoke('edit_bring_back', { id: row.id, key }).then(() => { say('Brought back. The one it replaced is kept for 30 days.'); edited(); }, (e) => { say(e); setBusy(false); });
  };
  return (
    <section><h3>Earlier versions</h3>
      <div className="hz-older">{list.map((o) => (
        <figure key={o.key}>{o.url ? <img src={o.url} alt="" /> : <div className="hz-older-gone" />}
          <figcaption>{dateTime(o.at)}</figcaption>
          <Button disabled={busy || !o.url} onClick={() => back(o.key)}>Bring back</Button></figure>
      ))}</div>
      <p className="hz-when">Each one is kept for 30 days after it was replaced.</p>
    </section>
  );
}

/* ---------- Image viewer ---------- */
const PACES = { 2: '2 seconds', 4: '4 seconds', 7: '7 seconds', 12: '12 seconds', 30: '30 seconds' };

export function Viewer({ lib, rows, start, show, onClose, say, edit }: { lib: Library; rows: Row[]; start: number; show?: boolean; onClose: (at: Row) => void; say: Say; edit: (r: Row) => void }) {
  const [i, setI] = useState(start);
  const [strip, setStrip] = useState(false);
  const [playing, setPlaying] = useState(!!show);
  const [pace, setPace] = useSaved<string>('pace', '7');
  const [film, setFilm] = useSaved('film', true), small = film && !strip && rows.length > 1;
  const [quiet, setQuiet] = useState(false);
  const zoom = useZoom();
  useEffect(zoom.reset, [i, strip]);
  const r = rows[i];
  const box = useRef<HTMLDivElement>(null);
  const last = useRef(0);
  const go = (by: number) => setI((n) => Math.max(0, Math.min(rows.length - 1, n + by)));
  const shell = useRef<HTMLDivElement>(null);
  const page = () => { const b = shell.current!.getBoundingClientRect(); return new DOMRect(b.x, b.y + 44, b.width, b.height - 44 - (shell.current!.querySelector<HTMLElement>('.hz-film')?.offsetHeight ?? 0)); };
  useLayoutEffect(() => { if (!show) grow(rows[start], page()); return settle; }, []);
  useEffect(() => { if (i !== start || strip) settle(); }, [i, strip]);
  const close = async () => {
    const w = getCurrentWindow(), full = await w.isFullscreen().catch(() => false), from = page();
    onClose(r);
    if (!full && !strip) requestAnimationFrame(() => requestAnimationFrame(() => grow(r, from, true)));
  };
  useEffect(() => { for (const n of [i + 1, i + 2, i - 1]) if (rows[n]) new Image().src = fileUrl(lib, rows[n]); }, [i]);
  useEffect(() => { if (strip) box.current?.querySelector(`[data-p="${i}"]`)?.scrollIntoView(); }, [strip]);
  useEffect(() => {
    const key = async (e: KeyboardEvent) => {
      const k = e.key;
      if (document.querySelector('.hz-cover')) return; // the editor, or a question
      if (e.ctrlKey && k === 'c') { invoke('copy_files', { files: [r.id] }).then(() => say('Copied'), say); return; }
      if (e.ctrlKey || e.altKey) return;
      if (k === 'Escape' || k === 'Backspace') close();
      else if (k === 's' || k === 'S') setStrip((s) => !s);
      else if ((k === 't' || k === 'T') && !strip) setFilm(!film);
      else if ((k === 'p' || k === 'P') && !strip) setPlaying(!playing);
      else if (k === ' ' && playing) { e.preventDefault(); setPlaying(false); }
      else if ((k === 'e' || k === 'E') && editable(r)) { setPlaying(false); edit(r); }
      else if (k === 'o') invoke('count_o', { item: r.item, up: true }).then(() => say('Counted'), say);
      else if (k === 'f' || k === 'F11') { e.preventDefault(); invoke('picture_full', { on: !(await getCurrentWindow().isFullscreen()) }).catch(say); }
      else if (!strip && (k === 'ArrowRight' || k === 'ArrowDown' || k === ' ' || k === 'PageDown')) { e.preventDefault(); go(1); }
      else if (!strip && (k === 'ArrowLeft' || k === 'ArrowUp' || k === 'PageUp')) { e.preventDefault(); go(-1); }
      else if (strip && (k === ' ' || k === 'ArrowDown' || k === 'ArrowUp')) { e.preventDefault(); box.current?.scrollBy({ top: (k === 'ArrowUp' ? -0.85 : 0.85) * innerHeight, behavior: 'smooth' }); }
    };
    addEventListener('keydown', key);
    return () => removeEventListener('keydown', key);
  });
  // A slideshow: the next picture is ready before it's shown, and the last one leads back to the first.
  const on = playing && !strip;
  useEffect(() => {
    if (!on || zoom.at.k > 1) return;
    let live = true;
    const next = (i + 1) % rows.length, img = new Image();
    img.src = fileUrl(lib, rows[next]);
    const t = setTimeout(() => img.decode().catch(() => {}).then(() => { if (live) setI(next); }), Number(pace) * 1000);
    return () => { live = false; clearTimeout(t); };
  }, [on, i, pace, zoom.at.k > 1]);
  // Meanwhile the bar and the mouse get out of the way, and the screen stays on.
  useEffect(() => {
    if (!on) return setQuiet(false);
    let t = window.setTimeout(() => setQuiet(true), 1500), lock: { release: () => void } | undefined, over = false;
    const wake = () => { setQuiet(false); clearTimeout(t); t = window.setTimeout(() => setQuiet(true), 2000); };
    (navigator as any).wakeLock?.request('screen').then((l: typeof lock) => { if (over) l?.release(); else lock = l; }, () => {});
    addEventListener('pointermove', wake);
    return () => { over = true; clearTimeout(t); removeEventListener('pointermove', wake); lock?.release(); };
  }, [on]);
  // However this goes away, the library isn't left fullscreen.
  useEffect(() => { if (show) invoke('picture_full', { on: true }).catch(() => {}); return () => { invoke('picture_full', { on: false }).catch(() => {}); }; }, []);
  // Scrolling keeps the page number right, so switching back lands on the page you were reading.
  const track = () => {
    const el = document.elementFromPoint(innerWidth / 2, innerHeight / 2)?.closest<HTMLElement>('[data-p]');
    if (el) setI(Number(el.dataset.p));
  };
  return (
    <div ref={shell} className={cx('hz-viewer', on && 'hz-show', quiet && 'hz-quiet')} role="dialog" aria-label="Image viewer">
      <div className="hz-viewer-bar">
        <IconButton icon="back" label="Back (Esc)" onClick={close} /><span className="hz-viewer-name">{label(r)}</span><span className="hz-viewer-n">{i + 1} / {rows.length}</span>
        {on && <Pick label="" value={pace} options={PACES as Record<string, string>} onChange={setPace} />}
        {rows.length > 1 && !strip && <IconButton icon={on ? 'pause' : 'play'} label={on ? 'Stop the slideshow (P)' : 'Slideshow (P)'} onClick={() => setPlaying(!playing)} />}
        {!strip && editable(r) && <IconButton icon="pen" label="Edit (E)" onClick={() => { setPlaying(false); edit(r); }} />}
        {rows.length > 1 && !strip && <IconButton icon="film" label={film ? 'Hide the small pictures (T)' : 'Show the small pictures (T)'} active={film} onClick={() => setFilm(!film)} />}
        <IconButton icon={strip ? 'image' : 'list'} label={strip ? 'One page at a time (S)' : 'Scroll all pages (S)'} onClick={() => setStrip(!strip)} />
      </div>
      {strip
        ? <div ref={box} className="hz-strip" onScroll={track}>{rows.map((p, n) => <img key={p.id} data-p={n} src={fileUrl(lib, p)} alt="" loading="lazy" style={{ aspectRatio: p.w && p.h ? `${p.w} / ${p.h}` : '3 / 4' }} />)}</div>
        : <div className={cx('hz-page', zoom.at.k > 1 && 'zoomed')} {...zoom.hand} onDoubleClick={zoom.reset} onClick={(e) => { if (zoom.at.k === 1) go(e.clientX < innerWidth / 3 ? -1 : 1); }} onWheel={(e) => { if (e.ctrlKey || zoom.at.k > 1) return zoom.wheel(e); const t = performance.now(); if (t - last.current > 60) { last.current = t; go(Math.sign(e.deltaY)); } }}>
          <img key={r.id} src={fileUrl(lib, r)} alt="" draggable={false} style={zoom.style} /></div>}
      {small && <Filmstrip {...{ lib, rows }} at={i} go={setI} size={56} />}
    </div>
  );
}

/* ---------- Stats ---------- */
function Months({ title, data }: { title: string; data: Array<[string, number]> }) {
  const [at, setAt] = useState<number | null>(null);
  // Months with nothing still take their place, so gaps look like gaps.
  const all: Array<[string, number]> = [];
  if (data.length) {
    const have = new Map(data), d = new Date(data[0][0] + '-15T12:00'), end = new Date();
    for (; d <= end || d.getMonth() === end.getMonth() && d.getFullYear() === end.getFullYear(); d.setMonth(d.getMonth() + 1)) {
      const k = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`;
      all.push([k, have.get(k) ?? 0]);
    }
  }
  const shown = all.slice(-36), max = Math.max(1, ...shown.map((m) => m[1]));
  const name = (k: string) => new Date(k + '-15T12:00').toLocaleDateString(WORDS, { month: 'long', year: 'numeric' });
  return (
    <section className="hz-chart"><h2>{title}</h2>
      <p>{at == null ? (shown.length ? `Busiest month: ${max.toLocaleString()}` : 'Nothing yet') : `${name(shown[at][0])}: ${shown[at][1].toLocaleString()}`}</p>
      <div className="hz-bars" onMouseLeave={() => setAt(null)}>{shown.map(([k, n], i) => (
        <div key={k} className={cx(at === i && 'on')} onMouseEnter={() => setAt(i)} aria-label={`${name(k)}: ${n}`}><i style={{ height: `${(n / max) * 100}%` }} />{(k.endsWith('-01') || i === 0) && <span>{k.slice(0, 4)}</span>}</div>))}</div>
    </section>
  );
}

export function Stats({ lib, open, say }: { lib: Library; open: (r: Row) => void; say: Say }) {
  const [s, setS] = useState<{ plays: Array<[string, number]>; os: Array<[string, number]> } | null>(null);
  useEffect(() => { invoke<any>('stats').then(setS, say); }, [lib]);
  const main = lib.rows.filter((r) => r.main), videos = main.filter((r) => r.video);
  const sum = (f: (r: Row) => number) => main.reduce((n, r) => n + f(r), 0);
  const hours = (n: number) => (n / 3600).toLocaleString(undefined, { maximumFractionDigits: n < 36000 ? 1 : 0 });
  const tiles: Array<[string, string]> = [[sum((r) => r.plays).toLocaleString(), 'plays'], [sum((r) => r.o).toLocaleString(), 'O-count'], [hours(sum((r) => r.watched)), 'hours watched'],
    [videos.length.toLocaleString(), 'videos'], [hours(videos.reduce((n, r) => n + r.dur, 0)), 'hours of video'], [(main.length - videos.length).toLocaleString(), 'images'], [bytes(sum((r) => (r.missing ? 0 : r.size))), 'on disk']];
  const top = (k: 'plays' | 'o') => [...main].filter((r) => r[k] > 0).sort((a, b) => b[k] - a[k]).slice(0, 10);
  const Top = ({ title, k }: { title: string; k: 'plays' | 'o' }) => (
    <section><h2>{title}</h2><ol className="hz-top">{top(k).map((r) => <li key={r.id}><button type="button" onClick={() => open(r)}><span>{label(r)}</span><b>{r[k]}</b></button></li>)}</ol></section>
  );
  return (
    <div className="hz-doc hz-stats">
      <div className="hz-tiles">{tiles.map(([n, l]) => <div key={l}><b>{n}</b><span>{l}</span></div>)}</div>
      <div className="hz-two"><Months title="Plays by month" data={s?.plays ?? []} /><Months title="O-count by month" data={s?.os ?? []} /></div>
      <div className="hz-two"><Top title="Most played" k="plays" /><Top title="Highest O-count" k="o" /></div>
    </div>
  );
}

/* ---------- Stash import ---------- */
type Report = { lines: Array<{ label: string; stash: number; hizou: number }>; skipped: string[] };
/** The report takes the place of `children` too. */
export function StashImport({ busy, after, say, again, children }: { busy: boolean; after: () => Promise<void>; say: Say; again?: boolean; children?: React.ReactNode }) {
  const [dir, setDir] = useState<string | null>(null);
  const [report, setReport] = useState<Report | null>(null);
  const [working, setWorking] = useState(false);
  useEffect(() => { invoke<string | null>('guess_stash').then(setDir, say); }, []);
  const run = async () => {
    setWorking(true);
    try { setReport(await invoke<Report>('import_stash', { dir })); } catch (e) { say(e); }
    setWorking(false);
  };
  if (report) return (
    <div className="hz-report"><h2>Your Stash library is in</h2>
      <table><thead><tr><th /><th>Stash</th><th>Hizou</th></tr></thead><tbody>{report.lines.map((l) => <tr key={l.label}><td>{l.label}</td><td>{l.stash.toLocaleString()}</td><td>{l.hizou.toLocaleString()}</td></tr>)}</tbody></table>
      <p>Hizou makes any missing covers and previews itself, in the background.{report.skipped.length > 0 && ` Not brought over: ${report.skipped.join(', ')}. They stay in the copy of your Stash database that Hizou keeps.`}</p>
      <Button variant="primary" onClick={after} disabled={busy}>{busy ? 'Checking your folders…' : 'Open my library'}</Button>
    </div>
  );
  return (
    <>{children}<div className="hz-import"><p className="hz-path">{dir ?? 'Choose the folder that has stash-go.sqlite in it.'}</p>
      <div className="hz-row"><Button disabled={!dir || busy || working} onClick={run}>{working ? 'Importing…' : again ? 'Import again' : 'Import from Stash'}</Button>
        <Button variant="ghost" disabled={busy || working} onClick={async () => { const d = await pickFolder({ directory: true, title: 'Your Stash folder' }); if (typeof d === 'string') setDir(d); }}>Choose another folder</Button></div>
    </div></>
  );
}

export function Welcome({ busy, after, addFolder, say }: { busy: boolean; after: () => Promise<void>; addFolder: () => void; say: Say }) {
  return (
    <div className="hz-welcome"><h1>Hizou <span>秘蔵</span></h1>
      <StashImport {...{ busy, after, say }}>
        <p>Add the folders your videos and images are in. Your files stay where they are.</p>
        <div className="hz-row"><Button variant="primary" icon="folder" disabled={busy} onClick={addFolder}>Add a folder</Button></div>
        <p className="hz-or">Coming from Stash? Bring your library over with its plays, O-counts, resume points, covers and previews. Stash itself isn't changed.</p>
      </StashImport>
    </div>
  );
}

/* ---------- Settings ---------- */
/** Colours only, with the storehouse's doors. */
export const THEMES: Record<string, string> = { light: 'Light', midnight: 'Midnight', oled: 'True black', forest: 'Forest', plum: 'Plum', nightshade: 'Nightshade', paper: 'Paper', rose: 'Rose' };
const KEYS: Array<[string, string]> = [['1 to 6', 'On the home page, go through that door'], ['R', 'Surprise me: open something at random'], ['Right-click', 'Anywhere: go to Settings or any other page'], ['Ctrl+F', 'Search'], ['Arrows, Enter', 'Move around and open'], ['I', 'Details'], ['Alt+←, mouse back', 'Go back'], ['Ctrl or Shift+click', 'Select files to tag (Ctrl+A for all)'], ['Ctrl+C, or drag', 'Copy files into another app'], ['Middle-click', 'Open a video in a tab, for later'], ['W', 'The wall: every video in sight plays its preview'], ['Ctrl+Tab, Ctrl+1 to 9', 'To the videos in tabs'], ['Ctrl+Shift+T', 'Open the last closed tab again'], ['Delete', 'To the Recycle Bin, or the vault\'s own for encrypted files'], ['-tag', 'In search, leaves a tag out'], ['F9', 'Hide: close every video, lock, shut the gates and minimize'],
  ['Space', 'Play or pause'], ['← →', '5 seconds (Ctrl: 1 minute)'], [', .', 'One frame'], ['Page Up / Down', 'Previous or next video'], ['Ctrl+Tab, Alt+→', 'Next tab (Ctrl+Shift+Tab, Alt+←: the one before)'], ['Ctrl+1 to 9', 'To that tab'], ['Alt+Shift+← →, or drag', 'Move the tab'], ['Ctrl+W, middle-click', 'Close a tab (right-click it for more)'], ['Ctrl+T', 'To the library, to open more. The video waits'], ['T', 'The little pictures under the video, on or off'], ['A', 'Autoplay: the next video plays when one ends'], ['R, in the player', 'Repeat: each video starts again when it ends'], ['Esc', 'Back to the library. Your tabs stay open'], ['O / Shift+O', 'Count, or take one back'], ['F, double-click', 'Fullscreen'], ['V / B', 'Subtitles / audio track'], ['[ ]', 'Speed'], ['P', 'Image viewer: slideshow'], ['S', 'Image viewer: scroll all pages. Comparing: slider'], ['Ctrl+wheel', 'Image viewer: zoom, then drag to move']];

export type Update = { current: string; ready: string | null; checked: number | null; auto: boolean };

/** Asks GitHub for a new version, and downloads it if there is one. */
export function useUpdateCheck(setUpdate: (u: Update) => void, say: Say) {
  const [state, setState] = useState<'' | 'checking' | 'done'>('');
  const check = () => { setState('checking'); invoke<Update>('check_update').then((u) => { setUpdate(u); setState('done'); }, (e) => { say(e); setState(''); }); };
  return { state, check };
}

function Updates({ update, setUpdate, say }: { update: Update; setUpdate: (u: Update) => void; say: Say }) {
  const { state, check } = useUpdateCheck(setUpdate, say);
  return (
    <section><h2>Updates</h2>
      <p role="status">{update.ready ? `Hizou ${update.ready} is downloaded and ready. You have ${update.current}. Updating closes Hizou and opens it again.`
        : `Hizou ${update.current}.${state === 'done' ? ' You have the newest version.' : update.checked ? ` Last checked ${dateTime(update.checked)}.` : ''}`}</p>
      <div className="hz-row">{update.ready && <Button variant="primary" onClick={() => invoke('install_update').catch(say)}>Update now</Button>}
        <Button disabled={state === 'checking'} onClick={check}>{state === 'checking' ? 'Checking…' : 'Check for updates'}</Button>
        <label className="hz-check"><input type="checkbox" checked={update.auto} onChange={(e) => invoke<Update>('set_auto_update', { on: e.target.checked }).then(setUpdate, say)} />Check twice a day</label></div>
      <p>Updates, and the tagger the first time you use it, come from Hizou's page on GitHub. Hizou uses the internet for nothing else, and nothing about your library is sent.</p></section>
  );
}

/** The password on the main gates (gate.rs), and the key for when it's forgotten. */
function GatePassword({ has, vault, say, done }: { has: boolean; vault: boolean; say: Say; done: () => void }) {
  const [old, setOld] = useState(''), [now, setNow] = useState(''), [again, setAgain] = useState(''), [key, setKey] = useState(''), [busy, setBusy] = useState(false);
  const save = (value: string) => {
    setBusy(true);
    invoke<string | null>('gate_set', { old, new: value }).then((k) => { setOld(''); setNow(''); setAgain(''); if (k) setKey(k); else say(value ? 'Password changed. Your recovery key is still the same.' : 'Password removed. The gates open by themselves again.'); done(); }, say).finally(() => setBusy(false));
  };
  const least = vault ? 10 : 6;
  const ready = !busy && now.length >= least && now === again && (!has || !!old);
  return (
    <section><h2>Password on the gates</h2>
      <p>Hizou opens to shut gates, and nothing gets past them without the password. F9 shuts them again. {vault ? 'It also opens your encrypted files, so make it a long one.' : "This keeps people out of Hizou. The files themselves aren't encrypted and can still be opened in File Explorer. Maximum security below changes that."}</p>
      <form className="hz-row" onSubmit={(e) => { e.preventDefault(); if (ready) save(now); }}>
        {has && <input className="hz-input" type="password" autoComplete="off" placeholder="Current password" aria-label="Current password or recovery key" value={old} onChange={(e) => setOld(e.target.value)} />}
        <input className="hz-input" type="password" autoComplete="off" placeholder={has ? 'New password' : 'Choose a password'} aria-label="New password" value={now} onChange={(e) => setNow(e.target.value)} />
        <input className="hz-input" type="password" autoComplete="off" placeholder="And again" aria-label="New password again" value={again} onChange={(e) => setAgain(e.target.value)} />
        <Button type="submit" disabled={!ready}>{has ? 'Change password' : 'Set password'}</Button>
        {has && !vault && <Button variant="danger" disabled={!old || busy} onClick={() => save('')}>Remove password</Button>}</form>
      {now && <p role="status">{now.length < least ? `Use at least ${least} characters.` : again && now !== again ? 'These two aren\'t the same.' : ''}</p>}
      {key && <Dialog title="Your recovery key" onClose={() => {}}>
        <p>If you ever forget the password, this opens the gates instead. Write it down or keep it in a password manager. Hizou can't show it again.</p>
        <p className="hz-recovery">{key}</p>
        <div className="hz-row"><Button variant="primary" onClick={() => setKey('')}>I've kept it safe</Button><Button icon="copy" onClick={() => invoke('copy_secret', { text: key }).then(() => say('Copied. It stays out of the clipboard history.'), say)}>Copy</Button></div></Dialog>}</section>
  );
}

/** What one click does. */
export type Taps = { image: 'details' | 'open'; video: 'details' | 'open' };
const TAPS = { details: 'Shows its details', open: 'Opens it right away' };

export function Settings({ openBin, vault, lib, busy, theme, setTheme, addFolder, scan, reload, after, say, update, setUpdate, atHome, setAtHome, taps, setTaps }: {
  openBin: () => void; vault: VaultJob; atHome: boolean; setAtHome: (on: boolean) => void; taps: Taps; setTaps: (t: Taps) => void;
  lib: Library; busy: boolean; theme: string; setTheme: (t: string) => void; addFolder: () => void; scan: () => void; reload: () => void; after: () => Promise<void>; say: Say; update: Update | null; setUpdate: (u: Update) => void;
}) {
  const [old, setOld] = useState('');
  const [wait, setWait] = useState(true);
  useEffect(() => { invoke<boolean>('tabs_wait').then(setWait, () => {}); }, []);
  const swatches = (list: Record<string, string>) => Object.entries(list).map(([id, name]) => <button key={id} type="button" data-theme={id} aria-pressed={theme === id} onClick={() => setTheme(id)}><i />{name}</button>);
  const [pin, setPin] = useState('');
  const savePin = (value: string) => invoke('set_pin', { old, new: value }).then(() => { setOld(''); setPin(''); say(value ? 'PIN saved' : 'PIN removed. Every folder is visible again.'); reload(); }, say);
  return (
    <div className="hz-doc hz-settings">
      <section><h2>Library folders</h2>
        <table className="hz-roots"><thead><tr><th>Folder</th><th>Videos</th><th>Images</th><th>Private</th><th /></tr></thead><tbody>{lib.roots.filter((r) => !inVault(r.path)).map((r) => {
          const set = (c: Partial<typeof r>) => invoke('set_root', { ...r, ...c }).then(reload, say);
          return <tr key={r.id}><td className="hz-path">{r.path}</td>{(['videos', 'images', 'private'] as const).map((k) => <td key={k}><input type="checkbox" aria-label={`${k}: ${r.path}`} checked={r[k]} disabled={busy} onChange={(e) => set({ [k]: e.target.checked })} /></td>)}
            <td><Button variant="ghost" disabled={busy} aria-label={`Remove ${r.path}`} onClick={() => invoke('remove_root', { id: r.id }).then(() => { say('Removed from Hizou. The files are still there, and adding the folder again brings its history back.'); reload(); }, say)}>Remove</Button></td></tr>;
        })}</tbody></table>
        <div className="hz-row"><Button icon="plus" onClick={addFolder}>Add a folder</Button><Button disabled={busy} onClick={scan}>Check for changes</Button></div>
        <p>Hizou shows these folders and everything inside them, right where they are, and checks them each time it starts. Files only move or go to the Recycle Bin when you say so.</p>
        {!lib.ffmpeg && <p>The short clips that play when the mouse is over a video, and automatic tags for videos, need ffmpeg. It's a free program that isn't on this PC. To add it, type <code>winget install Gyan.FFmpeg</code> in Windows Terminal, then restart Hizou.</p>}</section>
      <GatePassword has={lib.hasGate} vault={lib.sealed} say={say} done={reload} />
      <Vault lib={lib} job={vault} busy={busy} say={say} reload={reload} openBin={openBin} />
      <section><h2>Private folders</h2>
        <p>Folders ticked Private stay out of sight, with their plays and stats, until you enter the PIN. This hides them inside Hizou, and doesn't encrypt anything by itself.{lib.sealed && ' To hide a folder in the vault, right-click it.'}</p>
        <div className="hz-row">{lib.hasPin && <input className="hz-input" type="password" placeholder="Current PIN" aria-label="Current PIN" value={old} onChange={(e) => setOld(e.target.value)} />}
          <input className="hz-input" type="password" placeholder={lib.hasPin ? 'New PIN' : 'Choose a PIN'} aria-label="New PIN" value={pin} onChange={(e) => setPin(e.target.value)} />
          <Button disabled={!pin} onClick={() => savePin(pin)}>{lib.hasPin ? 'Change PIN' : 'Set PIN'}</Button>{lib.hasPin && <Button variant="danger" disabled={!old} onClick={() => savePin('')}>Remove PIN</Button>}</div></section>
      <section><h2>World</h2><p>Each has its own way in, its own place behind it and its own colors. The home page changes them too.</p>
        <div className="hz-themes">{swatches(WORLDS)}<button type="button" aria-pressed={theme === SURPRISE} onClick={() => setTheme(SURPRISE)}><i className="hz-any" />A different one every time</button></div>
        <h3>Or just colors, with the storehouse doors</h3><div className="hz-themes">{swatches(THEMES)}</div></section>
      <section><h2>When Hizou opens</h2><label className="hz-check hz-flush"><input type="checkbox" checked={atHome} onChange={(e) => setAtHome(e.target.checked)} />Open the doors and start on the home page</label></section>
      <section><h2>When you click</h2><div className="hz-row"><Pick label="An image" value={taps.image} options={TAPS} onChange={(image) => setTaps({ ...taps, image })} /><Pick label="A video" value={taps.video} options={TAPS} onChange={(video) => setTaps({ ...taps, video })} /></div>
        <p>With details first, a double-click opens it. Enter always does.</p>
        <label className="hz-check hz-flush"><input type="checkbox" checked={wait} onChange={(e) => { const on = e.target.checked; setWait(on); invoke('set_tabs_wait', { on }).catch((x) => { setWait(!on); say(x); }); }} />Going to an open tab leaves its video paused</label>
        <p>A video you open from the library always plays at once.</p></section>
      <section><h2>Stash</h2><p>Importing again updates the history that came from Stash. Anything counted in Hizou is kept.</p><StashImport again {...{ busy, after, say }} /></section>
      {update && <Updates {...{ update, setUpdate, say }} />}
      <Problems sealed={lib.sealed} />
      <section><h2>Keys</h2><dl className="hz-keys">{KEYS.map(([k, v]) => <React.Fragment key={k}><dt>{k}</dt><dd>{v}</dd></React.Fragment>)}</dl></section>
      <p>{many(lib.rows.filter((r) => r.missing).length, 'file')} in the library can't be found on disk. Their history is kept, and they come back by themselves if the files do.</p>
    </div>
  );
}
