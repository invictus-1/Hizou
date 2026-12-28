// Details, the image viewer, stats, settings and the first-run screen.
import { Filmstrip } from './Filmstrip';
import { useZoom } from './Files';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open as pickFolder } from '@tauri-apps/plugin-dialog';
import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { bytes, clock, coverUrl, dateTime, fileUrl, inVault, label, mediaUrl, quality, shownPath, type Library, type Row, type Tag } from './model';
import { grow, settle } from './motion';
import { Problems } from './Problems';
import { TagBox } from './Tags';
import { Vault } from './Vault';
import type { VaultJob } from './vaultText';
import { stored } from './Store';
import { Button, cx, Dialog, Icon, IconButton, Pick, Ticker, useSaved, useOver } from './ui';
import { editable } from './edit/Editor';
import { SURPRISE, WORLDS } from './worlds';
import { trx } from './rich';
import { gap, keys, lang, locale, num, said, sentences, tr, trn } from './words';
import { Language } from './Language';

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
    <section><h3>{tr('Jump to')}</h3><div className="hz-shots">{shots.map((s, i) => {
      const k = 78 / s.w;
      return (
        <button key={i} type="button" title={tr('Play from {time}', { time: clock(s.t) })} onClick={() => play(s.t)} style={{ height: Math.min(78, s.h * k) }}>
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
    <section><h3>{tr('Tags')}</h3><div className="hz-tags">
      {(all ? list : list.slice(0, 24)).map(({ t, score, at }) => (
        <span key={t.id} className={cx('hz-tag', score == null ? 'hz-tag-mine' : t.kind === 1 && 'hz-tag-who')}>
          <button type="button" title={tr('Show everything tagged {name}', { name: t.name })} onClick={() => go(t.id)}>{t.name}</button>
          {row.video && at != null && <button type="button" className="hz-tag-at" title={tr('Play from {time}', { time: clock(at) })} onClick={() => play(Math.max(0, at - 2))}>{clock(at)}</button>}
          <button type="button" className="hz-tag-x" aria-label={tr('Remove {name}', { name: t.name })} title={tr('Remove')} onClick={() => tag(t.name, false)}><Icon name="close" size={12} /></button>
        </span>))}
      {!all && list.length > 24 && <button type="button" onClick={() => setAll(true)}>{tr('{n} more', { n: list.length - 24 })}</button>}
    </div>
      <TagBox className="hz-input" list={lib.tags} value={text} onChange={setText} fresh label={tr('Add a tag')} placeholder={tr('Add a tag')} onPick={(name) => { tag(name, true); setText(''); }} /></section>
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
    [tr('Modified'), dateTime(row.modified)], [tr('Created'), dateTime(row.created)], [tr('Added'), dateTime(row.added)], [tr('Size'), bytes(row.size)],
    ...(row.sealed && !phone ? [[tr('Kept as'), row.sealed === 2 ? tr('Only in Hizou, encrypted') : tr('A file and an encrypted copy')] as [string, string]] : []),
    ...(row.w ? [[tr('Picture'), `${row.w} × ${row.h}${quality(row) && ` (${quality(row)})`}`] as [string, string]] : []),
    ...(row.video ? [[tr('Length'), clock(row.dur)], [tr('Format'), [d?.info.vcodec, d?.info.acodec, d?.info.fps && tr('{n} fps', { n: num(d.info.fps, { maximumFractionDigits: 2 }) })].filter(Boolean).join(', ')], [tr('Watched'), clock(row.watched)]] as Array<[string, string]> : []),
  ];
  return (
    <aside className="hz-details" aria-label={tr('Details')}>
      <div className="hz-details-head"><b>{tr('Details')}</b><IconButton icon="close" label={tr('Close details')} onClick={onClose} /></div>
      <div className="hz-details-body">
        {src && <button type="button" className="hz-art" onClick={() => play()} aria-label={row.video ? tr('Play') : tr('Open')}><img src={src} alt="" /></button>}
        <input className="hz-input hz-title" aria-label={tr('Title')} value={title} placeholder={label({ ...row, title: null })} onChange={(e) => setTitle(e.target.value)}
          onBlur={() => { if (title.trim() !== (row.title ?? '')) invoke('set_title', { item: row.item, title }).catch(say); }} onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); }} />
        <div className="hz-row">
          <Button variant="primary" icon="play" onClick={() => play()}>{!row.video ? tr('Open') : row.resume > 5 ? tr('Resume {time}', { time: clock(row.resume) }) : tr('Play')}</Button>
          <IconButton icon={row.fav ? 'heart-on' : 'heart'} label={row.fav ? tr('Remove from favorites') : tr('Add to favorites')} active={row.fav} onClick={() => favorite(row)} />
          <IconButton icon="spark" label={tr('More like this')} onClick={() => like(row)} />
          {edit && editable(row, phone) && <IconButton icon="pen" label={tr('Edit')} onClick={() => edit(row)} />}
          {cut && row.video && !row.missing && <IconButton icon="cut" label={tr('Trim and cut')} onClick={() => cut(row)} />}
          {rename && stored(lib, row) && !row.missing && <IconButton icon="text" label={tr('Rename')} onClick={() => rename(row)} />}
          {!phone && row.video && row.sealed < 2 && <IconButton icon="external" label={tr("Open in Dōga (plays there aren't counted)")} onClick={() => invoke('open_doga', { file: row.id }).catch(say)} />}
          {phone && row.sealed > 0 && <IconButton icon="copy" label={tr('Save an ordinary copy in Download')} onClick={() => invoke('vault_export', { files: [row.id], to: '/storage/emulated/0/Download' }).catch(say)} />}
          {!phone && row.sealed < 2 && <IconButton icon="folder" label={tr('Show in File Explorer')} onClick={() => invoke('show_in_folder', { file: row.id }).catch(say)} />}
        </div>
        <div className="hz-counts">
          <div><Ticker key={row.id} n={row.plays} /><span>{trn('plays||under a big number', row.plays)}</span></div>
          <div><Ticker key={row.id} n={row.o} /><span>{tr('O-count')}</span></div>
          <IconButton icon="undo" label={tr('Take back the last one counted in Hizou')} onClick={() => invoke('count_o', { item: row.item, up: false }).catch(say)} />
          <IconButton icon="plus" label={tr('Add one to the O-count')} onClick={() => invoke('count_o', { item: row.item, up: true }).catch(say)} />
        </div>
        {row.video && !!(row.media & 4) && <Scenes item={row.item} at={row.modified} play={play} />}
        {!!d?.markers.length && <section><h3>{tr('Markers')}</h3>{d.markers.map((m) => <button key={m.id} type="button" className="hz-mark" onClick={() => play(m.at)}><span>{clock(m.at)}</span>{m.title}</button>)}</section>}
        {d && <ItemTags {...{ lib, row, play, go }} info={d} tag={(name, on) => tagItems([row.item], name, on).then(() => setTurn((n) => n + 1))} />}
        <section><h3>{tr('File')}</h3><dl>{facts.map(([k, v]) => <React.Fragment key={k}><dt>{k}</dt><dd>{v}</dd></React.Fragment>)}</dl>
          <p className="hz-path">{d && shownPath(d.path)}</p>{d?.copies.map((c) => <p key={c} className="hz-path">{tr('Also at {path}', { path: shownPath(c) })}</p>)}</section>
        {!row.video && edited && <Older key={`${row.id}-${row.modified}`} row={row} phone={phone} edited={edited} say={say} />}
        {d?.info.details && <section><h3>{tr('Notes')}</h3><p>{d.info.details}</p></section>}
        {!!d?.urls.length && <section><h3>{tr('Links')}</h3>{d.urls.map((u) => <p key={u} className="hz-path">{u}</p>)}</section>}
        {!!d?.plays.length && <section><h3>{tr('Played')}</h3>{d.plays.slice(0, 20).map((t, i) => <p key={i} className="hz-when">{dateTime(t)}</p>)}{d.plays.length > 20 && <p className="hz-when">{tr('and {n} more', { n: d.plays.length - 20 })}</p>}</section>}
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
    invoke('edit_bring_back', { id: row.id, key }).then(() => { say(tr('Brought back. The one it replaced is kept for 30 days.')); edited(); }, (e) => { say(e); setBusy(false); });
  };
  return (
    <section><h3>{tr('Earlier versions')}</h3>
      <div className="hz-older">{list.map((o) => (
        <figure key={o.key}>{o.url ? <img src={o.url} alt="" /> : <div className="hz-older-gone" />}
          <figcaption>{dateTime(o.at)}</figcaption>
          <Button disabled={busy || !o.url} onClick={() => back(o.key)}>{tr('Bring back')}</Button></figure>
      ))}</div>
      <p className="hz-when">{tr('Each one is kept for 30 days after it was replaced.')}</p>
    </section>
  );
}

/* ---------- Image viewer ---------- */
const PACES = Object.fromEntries([2, 4, 7, 12, 30].map((n) => [n, trn('{n} seconds', n)]));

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
  useOver(shell);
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
      if (e.ctrlKey && k === 'c') { invoke('copy_files', { files: [r.id] }).then(() => say(tr('Copied')), say); return; }
      if (e.ctrlKey || e.altKey) return;
      if (k === 'Escape' || k === 'Backspace') close();
      else if (k === 's' || k === 'S') setStrip((s) => !s);
      else if ((k === 't' || k === 'T') && !strip) setFilm(!film);
      else if ((k === 'p' || k === 'P') && !strip) setPlaying(!playing);
      else if (k === ' ' && playing) { e.preventDefault(); setPlaying(false); }
      else if ((k === 'e' || k === 'E') && editable(r)) { setPlaying(false); edit(r); }
      else if (k === 'o') invoke('count_o', { item: r.item, up: true }).then(() => say(tr('Counted')), say);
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
    <div ref={shell} tabIndex={-1} className={cx('hz-viewer', on && 'hz-show', quiet && 'hz-quiet')} role="dialog" aria-label={tr('Image viewer')}>
      <div className="hz-viewer-bar">
        <IconButton icon="back" label={tr('Back (Esc)')} onClick={close} /><span className="hz-viewer-name">{label(r)}</span><span className="hz-viewer-n">{i + 1} / {rows.length}</span>
        {on && <Pick label="" value={pace} options={PACES as Record<string, string>} onChange={setPace} />}
        {rows.length > 1 && !strip && <IconButton icon={on ? 'pause' : 'play'} label={on ? tr('Stop the slideshow (P)') : tr('Slideshow (P)')} onClick={() => setPlaying(!playing)} />}
        {!strip && editable(r) && <IconButton icon="pen" label={tr('Edit (E)')} onClick={() => { setPlaying(false); edit(r); }} />}
        {rows.length > 1 && !strip && <IconButton icon="film" label={film ? tr('Hide the small pictures (T)') : tr('Show the small pictures (T)')} active={film} onClick={() => setFilm(!film)} />}
        <IconButton icon={strip ? 'image' : 'list'} label={strip ? tr('One page at a time (S)') : tr('Scroll all pages (S)')} onClick={() => setStrip(!strip)} />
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
  const name = (k: string) => new Date(k + '-15T12:00').toLocaleDateString(locale(), { month: 'long', year: 'numeric' });
  return (
    <section className="hz-chart"><h2>{title}</h2>
      <p>{at == null ? (shown.length ? tr('Busiest month: {n}', { n: max }) : tr('Nothing yet')) : `${name(shown[at][0])}: ${shown[at][1].toLocaleString(lang)}`}</p>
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
  const hours = (n: number) => num(n / 3600, { maximumFractionDigits: n < 36000 ? 1 : 0 });
  const tiles: Array<[string, string]> = [[sum((r) => r.plays).toLocaleString(lang), trn('plays||under a big number', sum((r) => r.plays))], [sum((r) => r.o).toLocaleString(lang), tr('O-count')], [hours(sum((r) => r.watched)), tr('hours watched||under a big number')],
    [videos.length.toLocaleString(lang), trn('videos||under a big number', videos.length)], [hours(videos.reduce((n, r) => n + r.dur, 0)), tr('hours of video||under a big number')], [(main.length - videos.length).toLocaleString(lang), trn('images||under a big number', main.length - videos.length)], [bytes(sum((r) => (r.missing ? 0 : r.size))), tr('on disk||under a size')]];
  const top = (k: 'plays' | 'o') => [...main].filter((r) => r[k] > 0).sort((a, b) => b[k] - a[k]).slice(0, 10);
  const Top = ({ title, k }: { title: string; k: 'plays' | 'o' }) => (
    <section><h2>{title}</h2><ol className="hz-top">{top(k).map((r) => <li key={r.id}><button type="button" onClick={() => open(r)}><span>{label(r)}</span><b>{r[k]}</b></button></li>)}</ol></section>
  );
  return (
    <div className="hz-doc hz-stats">
      <div className="hz-tiles">{tiles.map(([n, l]) => <div key={l}><b>{n}</b><span>{l}</span></div>)}</div>
      <div className="hz-two"><Months title={tr('Plays by month')} data={s?.plays ?? []} /><Months title={tr('O-count by month')} data={s?.os ?? []} /></div>
      <div className="hz-two"><Top title={tr('Most played')} k="plays" /><Top title={tr('Highest O-count')} k="o" /></div>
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
    <div className="hz-report"><h2>{tr('Your Stash library is in')}</h2>
      <table><thead><tr><th /><th>{'Stash'}</th><th>Hizou</th></tr></thead><tbody>{report.lines.map((l) => <tr key={l.label}><td>{said(l.label)}</td><td>{l.stash.toLocaleString(lang)}</td><td>{l.hizou.toLocaleString(lang)}</td></tr>)}</tbody></table>
      <p>{sentences(tr('Hizou makes any missing covers and previews itself, in the background.'), report.skipped.length > 0 && tr('Not brought over: {what}. They stay in the copy of your Stash database that Hizou keeps.', { what: report.skipped.map(said).join(', ') }))}</p>
      <Button variant="primary" onClick={after} disabled={busy}>{busy ? tr('Checking your folders…') : tr('Open my library')}</Button>
    </div>
  );
  return (
    <>{children}<div className="hz-import"><p className="hz-path">{dir ?? tr('Choose the folder that has stash-go.sqlite in it.')}</p>
      <div className="hz-row"><Button disabled={!dir || busy || working} onClick={run}>{working ? tr('Importing…') : again ? tr('Import again') : tr('Import from Stash')}</Button>
        <Button variant="ghost" disabled={busy || working} onClick={async () => { const d = await pickFolder({ directory: true, title: tr('Your Stash folder') }); if (typeof d === 'string') setDir(d); }}>{tr('Choose another folder')}</Button></div>
    </div></>
  );
}

export function Welcome({ busy, after, addFolder, say }: { busy: boolean; after: () => Promise<void>; addFolder: () => void; say: Say }) {
  return (
    <div className="hz-welcome"><h1>Hizou <span>秘蔵</span></h1>
      <StashImport {...{ busy, after, say }}>
        <p>{tr('Add the folders your videos and images are in. Your files stay where they are.')}</p>
        <div className="hz-row"><Button variant="primary" icon="folder" disabled={busy} onClick={addFolder}>{tr('Add a folder')}</Button></div>
        <p className="hz-or">{tr("Coming from Stash? Bring your library over with its plays, O-counts, resume points, covers and previews. Stash itself isn't changed.")}</p>
      </StashImport>
    </div>
  );
}

/* ---------- Settings ---------- */
/** Colours only, with the storehouse's doors. */
export const THEMES: Record<string, string> = { light: tr('Light'), midnight: tr('Midnight'), oled: tr('True black'), forest: tr('Forest'), plum: tr('Plum'), nightshade: tr('Nightshade'), paper: tr('Paper'), rose: tr('Rose') };
const KEYS: Array<[string, string]> = [[tr('1 to 6'), tr('On the home page, go through that door')], ['R', tr('Surprise me: open something at random')], [tr('Right-click'), tr('Anywhere: go to Settings or any other page')], [keys('Ctrl+F'), tr('Search')], [tr('Arrows, Enter'), tr('Move around and open')], ['I', tr('Details')], [tr('Alt+←, mouse back'), tr('Go back')], [tr('Space||key'), tr("Select the file you're on")], [tr('Ctrl or Shift+click'), tr('Select files to tag (Ctrl+A for all)')], [tr('Ctrl+C, or drag'), tr('Copy files into another app')], [tr('Middle-click'), tr('Open a video in a tab, for later')], ['W', tr('The wall: every video in sight plays its preview')], [tr('Ctrl+Tab, Ctrl+1 to 9'), tr('To the videos in tabs')], [keys('Ctrl+Shift+T'), tr('Open the last closed tab again')], [tr('Delete||key'), tr("To the Recycle Bin, or the vault's own for encrypted files")], [tr('-tag||typed into the search: a minus and a tag'), tr('In search, leaves a tag out')], ['F9', tr('Hide: close every video, lock, shut the gates and minimize')],
  [tr('Space||key'), tr('Play or pause')], ['← →', tr('5 seconds (Ctrl: 1 minute)')], [tr('Mouse wheel'), tr('Through the video (Ctrl: 1 minute)')], [tr('Shift+wheel, or over the loudspeaker'), tr('Volume')], [', .', tr('One frame')], [tr('Page Up / Down'), tr('Previous or next video')], [keys('Ctrl+Tab, Alt+→'), tr('Next tab (Ctrl+Shift+Tab, Alt+←: the one before)')], [tr('Ctrl+1 to 9'), tr('To that tab')], [tr('Alt+Shift+← →, or drag'), tr('Move the tab')], [tr('Ctrl+W, middle-click'), tr('Close a tab (right-click it for more)')], [keys('Ctrl+T'), tr('To the library, to open more. The video waits')], ['T', tr('The little pictures under the video, on or off')], ['A', tr('Autoplay: the next video plays when one ends')], [tr('R, in the player'), tr('Repeat: each video starts again when it ends')], [tr('Esc||key'), tr('Back to the library. Your tabs stay open')], [keys('O / Shift+O'), tr('Count, or take one back')], [tr('F, double-click'), tr('Fullscreen')], ['V / B', tr('Subtitles / audio track')], ['[ ]', tr('Speed')], ['P', tr('Image viewer: slideshow')], ['S', tr('Image viewer: scroll all pages. Comparing: slider')], [tr('Ctrl+wheel'), tr('Image viewer: zoom, then drag to move')]];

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
    <section><h2>{tr('Updates')}</h2>
      <p role="status">{update.ready ? tr('Hizou {ready} is downloaded and ready. You have {current}. Updating closes Hizou and opens it again.', { ready: update.ready, current: update.current })
        : sentences(`Hizou ${update.current}.`, state === 'done' ? tr('You have the newest version.') : update.checked && tr('Last checked {when}.', { when: dateTime(update.checked) }))}</p>
      <div className="hz-row">{update.ready && <Button variant="primary" onClick={() => invoke('install_update').catch(say)}>{tr('Update now')}</Button>}
        <Button disabled={state === 'checking'} onClick={check}>{state === 'checking' ? tr('Checking…') : tr('Check for updates')}</Button>
        <label className="hz-check"><input type="checkbox" checked={update.auto} onChange={(e) => invoke<Update>('set_auto_update', { on: e.target.checked }).then(setUpdate, say)} />{tr('Check twice a day')}</label></div>
      <p>{tr("Updates, and the tagger the first time you use it, come from Hizou's page on GitHub. Hizou uses the internet for nothing else, and nothing about your library is sent.")}</p></section>
  );
}

/** The password on the main gates (gate.rs), and the key for when it's forgotten. */
function GatePassword({ has, vault, say, done }: { has: boolean; vault: boolean; say: Say; done: () => void }) {
  const [old, setOld] = useState(''), [now, setNow] = useState(''), [again, setAgain] = useState(''), [key, setKey] = useState(''), [busy, setBusy] = useState(false);
  const save = (value: string) => {
    setBusy(true);
    invoke<string | null>('gate_set', { old, new: value }).then((k) => { setOld(''); setNow(''); setAgain(''); if (k) setKey(k); else say(value ? tr('Password changed. Your recovery key is still the same.') : tr('Password removed. The gates open by themselves again.')); done(); }, say).finally(() => setBusy(false));
  };
  const least = vault ? 10 : 6;
  const ready = !busy && now.length >= least && now === again && (!has || !!old);
  return (
    <section><h2>{tr('Password on the gates')}</h2>
      <p>{tr('Hizou opens to shut gates, and nothing gets past them without the password. F9 shuts them again.')}{gap()}{vault ? tr('It also opens your encrypted files, so make it a long one.') : tr("This keeps people out of Hizou. The files themselves aren't encrypted and can still be opened in File Explorer. Maximum security below changes that.")}</p>
      <form className="hz-row" onSubmit={(e) => { e.preventDefault(); if (ready) save(now); }}>
        {has && <input className="hz-input" type="password" autoComplete="off" placeholder={tr('Current password')} aria-label={tr('Current password or recovery key')} value={old} onChange={(e) => setOld(e.target.value)} />}
        <input className="hz-input" type="password" autoComplete="off" placeholder={has ? tr('New password') : tr('Choose a password')} aria-label={tr('New password')} value={now} onChange={(e) => setNow(e.target.value)} />
        <input className="hz-input" type="password" autoComplete="off" placeholder={tr('And again')} aria-label={tr('New password again')} value={again} onChange={(e) => setAgain(e.target.value)} />
        <Button type="submit" disabled={!ready}>{has ? tr('Change password') : tr('Set password')}</Button>
        {has && !vault && <Button variant="danger" disabled={!old || busy} onClick={() => save('')}>{tr('Remove password')}</Button>}</form>
      {now && <p role="status">{now.length < least ? tr('Use at least {least} characters.', { least }) : again && now !== again ? tr("These two aren't the same.") : ''}</p>}
      {key && <Dialog title={tr('Your recovery key')} onClose={() => {}}>
        <p>{tr("If you ever forget the password, this opens the gates instead. Write it down or keep it in a password manager. Hizou can't show it again.")}</p>
        <p className="hz-recovery">{key}</p>
        <div className="hz-row"><Button variant="primary" onClick={() => setKey('')}>{tr("I've kept it safe")}</Button><Button icon="copy" onClick={() => invoke('copy_secret', { text: key }).then(() => say(tr('Copied. It stays out of the clipboard history.')), say)}>{tr('Copy')}</Button></div></Dialog>}</section>
  );
}

/** What one click does. */
export type Taps = { image: 'details' | 'open'; video: 'details' | 'open' };
const TAPS = { details: tr('Shows its details'), open: tr('Opens it right away') };

export function Settings({ openBin, vault, lib, busy, theme, setTheme, addFolder, scan, reload, after, say, update, setUpdate, atHome, setAtHome, taps, setTaps }: {
  openBin: () => void; vault: VaultJob; atHome: boolean; setAtHome: (on: boolean) => void; taps: Taps; setTaps: (t: Taps) => void;
  lib: Library; busy: boolean; theme: string; setTheme: (t: string) => void; addFolder: () => void; scan: () => void; reload: () => void; after: () => Promise<void>; say: Say; update: Update | null; setUpdate: (u: Update) => void;
}) {
  const [old, setOld] = useState('');
  const [wait, setWait] = useState(true);
  useEffect(() => { invoke<boolean>('tabs_wait').then(setWait, () => {}); }, []);
  const swatches = (list: Record<string, string>) => Object.entries(list).map(([id, name]) => <button key={id} type="button" data-theme={id} aria-pressed={theme === id} onClick={() => setTheme(id)}><i />{name}</button>);
  const [pin, setPin] = useState('');
  const savePin = (value: string) => invoke('set_pin', { old, new: value }).then(() => { setOld(''); setPin(''); say(value ? tr('PIN saved') : tr('PIN removed. Every folder is visible again.')); reload(); }, say);
  return (
    <div className="hz-doc hz-settings">
      <section><h2>{tr('Library folders')}</h2>
        <table className="hz-roots"><thead><tr><th>{tr('Folder')}</th><th>{tr('Videos')}</th><th>{tr('Images')}</th><th>{tr('Private')}</th><th /></tr></thead><tbody>{lib.roots.filter((r) => !inVault(r.path)).map((r) => {
          const set = (c: Partial<typeof r>) => invoke('set_root', { ...r, ...c }).then(reload, say);
          return <tr key={r.id}><td className="hz-path">{r.path}</td>{(['videos', 'images', 'private'] as const).map((k) => <td key={k}><input type="checkbox" aria-label={`${{ videos: tr('Videos'), images: tr('Images'), private: tr('Private') }[k]}: ${r.path}`} checked={r[k]} disabled={busy} onChange={(e) => set({ [k]: e.target.checked })} /></td>)}
            <td><Button variant="ghost" disabled={busy} aria-label={tr('Remove {path}', { path: r.path })} onClick={() => invoke('remove_root', { id: r.id }).then(() => { say(tr('Removed from Hizou. The files are still there, and adding the folder again brings its history back.')); reload(); }, say)}>{tr('Remove')}</Button></td></tr>;
        })}</tbody></table>
        <div className="hz-row"><Button icon="plus" onClick={addFolder}>{tr('Add a folder')}</Button><Button disabled={busy} onClick={scan}>{tr('Check for changes')}</Button></div>
        <p>{tr('Hizou shows these folders and everything inside them, right where they are, and checks them each time it starts. Files only move or go to the Recycle Bin when you say so.')}</p>
        {!lib.ffmpeg && <p>{trx("The short clips that play when the mouse is over a video, and automatic tags for videos, need ffmpeg. It's a free program that isn't on this PC. To add it, type {command} in Windows Terminal, then restart Hizou.", { command: <code>winget install Gyan.FFmpeg</code> })}</p>}</section>
      <GatePassword has={lib.hasGate} vault={lib.sealed} say={say} done={reload} />
      <Vault lib={lib} job={vault} busy={busy} say={say} reload={reload} openBin={openBin} />
      <section><h2>{tr('Private folders')}</h2>
        <p>{sentences(tr("Folders ticked Private stay out of sight, with their plays and stats, until you enter the PIN. This hides them inside Hizou, and doesn't encrypt anything by itself."), lib.sealed && tr('To hide a folder in the vault, right-click it.'))}</p>
        <div className="hz-row">{lib.hasPin && <input className="hz-input" type="password" placeholder={tr('Current PIN')} aria-label={tr('Current PIN')} value={old} onChange={(e) => setOld(e.target.value)} />}
          <input className="hz-input" type="password" placeholder={lib.hasPin ? tr('New PIN') : tr('Choose a PIN')} aria-label={tr('New PIN')} value={pin} onChange={(e) => setPin(e.target.value)} />
          <Button disabled={!pin} onClick={() => savePin(pin)}>{lib.hasPin ? tr('Change PIN') : tr('Set PIN')}</Button>{lib.hasPin && <Button variant="danger" disabled={!old} onClick={() => savePin('')}>{tr('Remove PIN')}</Button>}</div></section>
      <Language say={say} />
      <section><h2>{tr('World')}</h2><p>{tr('Each has its own way in, its own place behind it and its own colors. The home page changes them too.')}</p>
        <div className="hz-themes">{swatches(WORLDS)}<button type="button" aria-pressed={theme === SURPRISE} onClick={() => setTheme(SURPRISE)}><i className="hz-any" />{tr('A different one every time')}</button></div>
        <h3>{tr('Or just colors, with the storehouse doors')}</h3><div className="hz-themes">{swatches(THEMES)}</div></section>
      <section><h2>{tr('When Hizou opens')}</h2><label className="hz-check hz-flush"><input type="checkbox" checked={atHome} onChange={(e) => setAtHome(e.target.checked)} />{tr('Open the doors and start on the home page')}</label></section>
      <section><h2>{tr('When you click')}</h2><div className="hz-row"><Pick label={tr('An image')} value={taps.image} options={TAPS} onChange={(image) => setTaps({ ...taps, image })} /><Pick label={tr('A video')} value={taps.video} options={TAPS} onChange={(video) => setTaps({ ...taps, video })} /></div>
        <p>{tr('With details first, a double-click opens it. Enter always does.')}</p>
        <label className="hz-check hz-flush"><input type="checkbox" checked={wait} onChange={(e) => { const on = e.target.checked; setWait(on); invoke('set_tabs_wait', { on }).catch((x) => { setWait(!on); say(x); }); }} />{tr('Going to an open tab leaves its video paused')}</label>
        <p>{tr('A video you open from the library always plays at once.')}</p></section>
      <section><h2>{'Stash'}</h2><p>{tr('Importing again updates the history that came from Stash. Anything counted in Hizou is kept.')}</p><StashImport again {...{ busy, after, say }} /></section>
      {update && <Updates {...{ update, setUpdate, say }} />}
      <Problems sealed={lib.sealed} />
      <section><h2>{tr('Keys')}</h2><dl className="hz-keys">{KEYS.map(([k, v]) => <React.Fragment key={k}><dt>{k}</dt><dd>{v}</dd></React.Fragment>)}</dl></section>
      <p>{trn("{n} files in the library can't be found on disk. Their history is kept, and they come back by themselves if the files do.", lib.rows.filter((r) => r.missing).length)}</p>
    </div>
  );
}
