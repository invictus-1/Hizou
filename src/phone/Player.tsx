// The controls over a video. The video itself is behind the page (MainActivity.kt), which is
// see-through while this is open.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Filmstrip } from '../Filmstrip';
import { clock, type Library, type Row } from '../model';
import { hearts, still } from '../motion';
import { sheetOf, shotsOf, type Shot } from '../Panels';
import { cx, Icon, IconButton, Ticker } from '../ui';
import { useBack } from './back';
import { Scenes } from './Scenes';
import { Choice, Sheet } from './Sheet';
import { Still } from './Still';
import { lang, locale, tr } from '../words';

export type Playing = { title: string; plays: number; o: number; index: number; total: number; marks: Array<{ t: number; name: string }>; resumed: boolean; autoplay: boolean; repeat: boolean };
type Time = { pos: number; dur: number; paused: boolean; end: boolean; busy: boolean; w: number | null; h: number | null; speed: number | null };
type Track = { id: number; type: string; lang?: string; title?: string; selected?: boolean; 'demux-channel-count'?: number };

const tell = (what: string, value?: string | number) => invoke('player_do', { what, value: value == null ? null : String(value) }).catch(() => {});
const SPEEDS: Array<[number, string]> = [[0.5, '0.5×'], [0.75, '0.75×'], [1, '1×'], [1.25, '1.25×'], [1.5, '1.5×'], [2, '2×']];
const trackName = (t: Track, n: number) => [t.title, t.lang && languageOf(t.lang)].filter(Boolean).join(', ') || tr('Track {n}', { n: n + 1 });
const languageOf = (code: string) => { try { return new Intl.DisplayNames(locale(), { type: 'language' }).of(code) ?? code; } catch { return code; } };

/** The little picture for a moment, above the finger. */
function Peek({ shots, item, at, t }: { shots: Shot[]; item: number; at: number; t: number }) {
  let s = shots[0];
  for (const x of shots) if (x.t <= t) s = x; else break;
  const k = Math.min(150 / s.w, 110 / s.h);
  return <span className="ph-peek" style={{ width: s.w * k, height: s.h * k }}><i style={{ width: s.w, height: s.h, transform: `scale(${k})`, backgroundImage: `url(${sheetOf(item, at)})`, backgroundPosition: `-${s.x}px -${s.y}px` }} /></span>;
}

export function Player({ lib, info, row, rows, i, go, film, scenes, setScenes, favorite, details, del, turns, hush }: {
  lib: Library; info: Playing; row: Row | undefined; /** Everything you can swipe to from here, pictures too. */ rows: Row[]; i: number; go: (i: number) => void; /** The strip of small pictures. */ film: boolean; /** The one with moments of this video. */ scenes: boolean; setScenes: (on: boolean) => void;
  favorite: (r: Row) => void; details: (r: Row) => void; del: ((r: Row) => void) | null; /** Turns the screen the way a video fits. */ turns: boolean; /** Something is open on top, which the back button closes. */ hush: boolean;
}) {
  const [autoTurn] = useState(turns);
  const [time, setTime] = useState<Time>({ pos: 0, dur: row?.dur ?? 0, paused: false, end: false, busy: true, w: null, h: null, speed: 1 });
  const [bars, setBars] = useState(true), [more, setMore] = useState(false), [tracks, setTracks] = useState<Track[]>([]), [fill, setFill] = useState(false), [fast, setFast] = useState(false);
  const [drag, setDrag] = useState<number | null>(null), [jump, setJump] = useState(0), [shots, setShots] = useState<Shot[]>([]), [from, setFrom] = useState(false);
  const [way, setWay] = useState<'' | 'wide' | 'tall'>('');
  const t = useRef(time); t.current = time;
  const held = useRef<number | null>(null), sent = useRef(0);
  useBack(!hush && (() => tell('close')));
  useEffect(() => { if (hush) tell('pause', 'yes'); }, [hush]);

  useEffect(() => { const off = listen<Time>('player-time', (e) => { if (held.current == null) setTime(e.payload); }); return () => { off.then((f) => f()); }; }, []);
  // Each video: its little pictures, and the way round it fits best.
  useEffect(() => {
    setShots([]); setFrom(info.resumed); setWay('');
    // The engine says where this one is in a moment. Until then it isn't where the last one was.
    setTime((x) => ({ ...x, pos: 0, dur: row?.dur ?? 0, end: false, busy: true, w: null, h: null }));
    if (row && row.media & 4) { let on = true; shotsOf(row.item, row.modified).then((s) => on && setShots(s), () => {}); return () => { on = false; }; }
  }, [row?.id]);
  // The library knows its shape before the engine does, whose answer may still be about the last one.
  const shape = row?.w && row.h ? row.w / row.h : time.w && time.h ? time.w / time.h : 0;
  useEffect(() => { if (!way && shape && autoTurn) { const w = shape > 1.1 ? 'wide' : 'tall'; setWay(w); invoke('phone_turn', { way: w }).catch(() => {}); } }, [shape, way]);
  useEffect(() => () => { invoke('phone_turn', { way: 'free' }).catch(() => {}); invoke('phone_bars', { light: false, hidden: false }).catch(() => {}); }, []);
  useEffect(() => { if (from) { const id = setTimeout(() => setFrom(false), 6000); return () => clearTimeout(id); } }, [from, row?.id]);

  // The controls leave by themselves while something plays.
  const seen = bars || time.paused || time.end || drag != null;
  useEffect(() => { invoke('phone_bars', { light: false, hidden: !seen }).catch(() => {}); }, [seen]);
  const rest = useRef(0);
  const wake = () => { setBars(true); clearTimeout(rest.current); rest.current = window.setTimeout(() => setBars(false), 3200); };
  useEffect(() => { wake(); return () => clearTimeout(rest.current); }, [row?.id, time.paused]);

  const seek = (to: number, exact = true) => { const p = Math.max(0, Math.min(t.current.dur || to, to)); tell(exact ? 'seek' : 'scrub', p.toFixed(2)); setTime((x) => ({ ...x, pos: p, end: false })); };
  const toggle = () => { const go = time.paused || time.end; tell('pause', go ? 'no' : 'yes'); setTime((x) => ({ ...x, paused: !go, end: false, pos: x.end ? 0 : x.pos })); };
  const openMore = () => { invoke<string | null>('player_tracks').then((s) => setTracks(s ? JSON.parse(s) : []), () => {}); setMore(true); };

  /** Until the video moves, its cover is in front: the engine may still show the one before. */
  const [clear, setClear] = useState(0), hidden = clear !== row?.id, began = useRef(0);
  useEffect(() => { began.current = 0; const id = setTimeout(() => setClear(row?.id ?? 0), 2500); return () => clearTimeout(id); }, [row?.id]);
  useEffect(() => { if (hidden && !time.busy && time.w && ++began.current > 2) setClear(row?.id ?? 0); }, [time]);
  /** On to a picture: it's in front already, while the engine is still closing the video. */
  const away = !!rows[i] && rows[i].id !== row?.id;

  // The line: the place under the finger shows at once, the video follows a few times a second.
  const line = useRef<HTMLDivElement>(null);
  const place = (e: React.PointerEvent) => { const b = line.current!.getBoundingClientRect(); return Math.max(0, Math.min(1, (e.clientX - b.left) / b.width)) * t.current.dur; };
  const scrub = (to: number) => { held.current = to; setDrag(to); if (!shots.length && performance.now() - sent.current > 180) { sent.current = performance.now(); tell('scrub', to.toFixed(2)); } };
  const release = () => { const to = held.current; held.current = null; setDrag(null); if (to != null) seek(to); wake(); };

  // Next to it are the files before and after. They slide in over the video, which itself can't be moved.
  const side = useRef<HTMLDivElement>(null), dusk = useRef<HTMLDivElement>(null), going = useRef(false);
  const slideTo = (x: number, smooth = false) => { const el = side.current!; el.style.transition = smooth && !still() ? 'transform 220ms cubic-bezier(.2,.8,.2,1)' : 'none'; el.style.transform = `translateX(${x}px)`; };
  const dim = (n: number) => { dusk.current!.style.opacity = String(n); };
  const next = useRef(go); next.current = go;
  const sliding = useRef(0);
  useEffect(() => () => clearTimeout(sliding.current), []);
  const swipe = (by: number) => {
    if (!rows[i + by]) return slideTo(0, true);
    going.current = true;
    slideTo(-by * innerWidth, true);
    sliding.current = window.setTimeout(() => next.current(i + by), still() ? 0 : 215);
  };
  // There: what slid in is now the one in front.
  useLayoutEffect(() => { going.current = false; slideTo(0); dim(0); }, [row?.id, i]);

  // On the picture: a tap for the controls, two at a side to skip, sideways for the next one, down to close, holding for double speed.
  const g = useRef({ x: 0, y: 0, t: 0, kind: '' as '' | 'side' | 'down' | 'fast' | 'no', timer: 0, tapAt: 0, tapTimer: 0, skip: 0 });
  /** Double speed ends with the finger that asked for it, or as a second one comes. */
  const slower = () => { setFast(false); tell('speed', speed); };
  const down = (e: React.PointerEvent) => {
    const a = g.current;
    if (!e.isPrimary) { clearTimeout(a.timer); if (a.kind === 'side') slideTo(0, true); if (a.kind === 'fast') slower(); dim(0); a.kind = 'no'; return; }
    if (going.current) { a.kind = 'no'; return; }
    e.currentTarget.setPointerCapture(e.pointerId);
    Object.assign(a, { x: e.clientX, y: e.clientY, t: performance.now(), kind: '' });
    a.timer = window.setTimeout(() => { if (!t.current.paused) { a.kind = 'fast'; setFast(true); tell('speed', 2); } }, 480);
  };
  const move = (e: React.PointerEvent) => {
    const a = g.current, dx = e.clientX - a.x;
    if (!e.isPrimary || a.kind === 'fast' || a.kind === 'no') return;
    const dy = e.clientY - a.y;
    if (!a.kind) { if (Math.hypot(dx, dy) < 14) return; clearTimeout(a.timer); a.kind = Math.abs(dx) > Math.abs(dy) ? 'side' : dy > 0 ? 'down' : 'no'; }
    if (a.kind === 'side') slideTo(rows[i - Math.sign(dx)] ? dx : dx / 4);
    if (a.kind === 'down') dim(Math.max(0, Math.min(0.8, dy / 400)));
  };
  const up = (e: React.PointerEvent) => {
    const a = g.current;
    if (!e.isPrimary) return;
    clearTimeout(a.timer);
    if (a.kind === 'fast') return slower();
    const dx = e.clientX - a.x, dy = e.clientY - a.y, quick = performance.now() - a.t < 250, off = e.type === 'pointercancel';
    if (a.kind === 'side') return !off && (Math.abs(dx) > innerWidth * 0.3 || (quick && Math.abs(dx) > 40)) ? swipe(dx < 0 ? 1 : -1) : slideTo(0, true);
    if (a.kind === 'down') { if (!off && (dy > 130 || (quick && dy > 60))) tell('close'); else dim(0); return; }
    if (a.kind || e.type === 'pointercancel') return;
    const side = e.clientX < innerWidth / 3 ? -1 : e.clientX > (innerWidth * 2) / 3 ? 1 : 0, at = performance.now();
    if (at - a.tapAt < 300) {
      clearTimeout(a.tapTimer); a.tapAt = side ? at : 0;
      if (!side) return toggle();
      a.skip = Math.sign(a.skip) === side ? a.skip + side * 10 : side * 10;
      setJump(a.skip); seek(t.current.pos + side * 10);
      a.tapTimer = window.setTimeout(() => { a.skip = 0; setJump(0); }, 700);
      return;
    }
    a.tapAt = at;
    a.tapTimer = window.setTimeout(() => (bars ? setBars(false) : wake()), 300);
  };
  const [speed, setSpeed] = useState(1);
  useEffect(() => { setSpeed(1); setFill(false); tell('fill', 'no'); }, [row?.id]);
  const turn = () => { const w = way ? (way === 'wide' ? 'tall' : 'wide') : innerWidth > innerHeight ? 'tall' : 'wide'; setWay(w); invoke('phone_turn', { way: w }).catch(() => {}); };

  const pos = drag ?? time.pos, part = time.dur ? (pos / time.dur) * 100 : 0;
  const sound = tracks.filter((x) => x.type === 'audio'), subs = tracks.filter((x) => x.type === 'sub');
  const choose = (what: 'aid' | 'sid', id: number) => { tell(what, id || 'no'); setTracks(tracks.map((x) => (x.type === (what === 'aid' ? 'audio' : 'sub') ? { ...x, selected: x.id === id } : x))); };
  return (
    <div className={cx('ph-player', !seen && 'bare')} role="dialog" aria-label={tr('Video player')}>
      {hidden && row && <div className="ph-panel"><Still lib={lib} r={row} /></div>}
      <div ref={dusk} className="ph-dusk" />
      <div ref={side} className="ph-sides">{!away && [-1, 1].map((by) => rows[i + by] && <div key={rows[i + by].id} className="ph-panel" style={{ transform: `translateX(${by * 100}%)` }}><Still lib={lib} r={rows[i + by]} /></div>)}</div>
      {away && <div className="ph-panel"><Still lib={lib} r={rows[i]} /></div>}
      <div className="ph-hand" onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up} />
      {jump !== 0 && <div className={cx('ph-jump', jump < 0 ? 'l' : 'r')}><Icon name={jump < 0 ? 'back' : 'next'} size={30} />{Math.abs(jump)} s</div>}
      {fast && <div className="ph-fastnote">2×</div>}
      {time.busy && !time.paused && drag == null && <div className="ph-spin" role="status" aria-label={tr('Loading')} />}
      <div className="ph-vbar top"><IconButton icon="back" label={tr('Close the video')} onClick={() => tell('close')} /><span>{info.title.replace(/\.[^.\s]{2,4}$/, '')}</span>{rows.length > 1 && <em>{(i + 1).toLocaleString(lang)} / {rows.length.toLocaleString(lang)}</em>}{row && <IconButton icon="info" label={tr('Details')} onClick={() => details(row)} />}<IconButton icon="settings" label={tr('Speed, sound and subtitles')} onClick={openMore} /></div>
      <div className={cx('ph-mid', jump !== 0 && 'away')}>
        {info.total > 1 && <button type="button" className="ph-round" aria-label={tr('The video before')} disabled={info.index <= 1} onClick={() => tell('prev')}><Icon name="last" /></button>}
        <button type="button" className="ph-round big" aria-label={time.end ? tr('Play again') : time.paused ? tr('Play') : tr('Pause')} onClick={toggle}><Icon name={time.end ? 'again' : time.paused ? 'play' : 'pause'} /></button>
        {info.total > 1 && <button type="button" className="ph-round" aria-label={tr('The next video')} disabled={info.index >= info.total} onClick={() => tell('next')}><Icon name="following" /></button>}</div>
      <div className="ph-low">
        {from && <button type="button" className="ph-pill" onClick={() => { seek(0); setFrom(false); }}>{tr('Carried on where you stopped. Start over?')}</button>}
        <div className="ph-acts">{row && <IconButton icon={row.fav ? 'heart-on' : 'heart'} label={row.fav ? tr('Remove from favorites') : tr('Add to favorites')} active={row.fav} onClick={() => favorite(row)} />}
          <button type="button" className="ph-o" aria-label={tr('Add one to the O-count')} onClick={() => { hearts(); tell('o'); }}>O <Ticker n={info.o} /></button><span />
          {del && row && <IconButton icon="trash" label={tr('Delete')} onClick={() => del(row)} />}
          <IconButton icon="fill" label={fill ? tr('Show the whole picture') : tr('Fill the screen')} active={fill} onClick={() => { setFill(!fill); tell('fill', fill ? 'no' : 'yes'); }} />
          <IconButton icon="turn" label={tr('Turn the picture')} onClick={turn} /></div>
        <div className="ph-time"><span>{clock(pos)}</span>
          <div ref={line} className="ph-line" role="slider" tabIndex={0} aria-label={tr('Where in the video')} aria-valuemin={0} aria-valuemax={Math.round(time.dur)} aria-valuenow={Math.round(pos)} aria-valuetext={clock(pos)}
            onPointerDown={(e) => { g.current.kind = ''; e.currentTarget.setPointerCapture(e.pointerId); scrub(place(e)); }} onPointerMove={(e) => { if (held.current != null) scrub(place(e)); }} onPointerUp={release} onPointerCancel={release}>
            <i style={{ width: `${part}%` }} />{info.marks.map((m) => time.dur > 0 && <u key={m.t} style={{ left: `${(m.t / time.dur) * 100}%` }} />)}<b style={{ left: `${part}%` }} />
            {drag != null && <span className="ph-at" style={{ left: `clamp(75px, ${part}%, calc(100% - 75px))` }}>{shots.length > 0 && row && <Peek {...{ shots }} item={row.item} at={row.modified} t={drag} />}{clock(drag)}</span>}</div>
          <span>{clock(time.dur)}</span></div>
        {scenes && shots.length > 1 && row && <Scenes {...{ shots, pos }} item={row.item} at={row.modified} dur={time.dur} go={(to) => seek(to)} touched={wake} />}
        {film && rows.length > 1 && <Filmstrip {...{ lib, rows }} at={i} go={(to) => next.current(to)} touched={wake} />}</div>
      {more && <Sheet title={tr('This video')} onClose={() => setMore(false)}>
        <Choice label={tr('Speed')} value={speed} options={SPEEDS} onChange={(v) => { setSpeed(v); tell('speed', v); }} />
        {sound.length > 1 && <Choice label={tr('Sound')} value={sound.find((x) => x.selected)?.id ?? 0} options={sound.map((x, n) => [x.id, trackName(x, n)])} onChange={(v) => choose('aid', v)} />}
        {subs.length > 0 && <Choice label={tr('Subtitles')} value={subs.find((x) => x.selected)?.id ?? 0} options={[[0, tr('Off')], ...subs.map((x, n): [number, string] => [x.id, trackName(x, n)])]} onChange={(v) => choose('sid', v)} />}
        {info.marks.length > 0 && <div className="ph-choice"><span>{tr('Markers')}</span><div>{info.marks.map((m) => <button key={m.t} type="button" onClick={() => { seek(m.t); setMore(false); }}>{clock(m.t)} {m.name}</button>)}</div></div>}
        {shots.length > 1 && <Choice label={tr('Moments of the video')} value={scenes ? 1 : 0} options={[[1, tr('Show them')], [0, tr('Leave them out')]]} onChange={(v) => setScenes(!!v)} />}
        <Choice label={tr('When it ends')} value={info.repeat ? 2 : info.autoplay ? 1 : 0} options={[[0, tr('Stop')], [1, tr('Play the next one')], [2, tr('Play it again')]]} onChange={(v) => { if ((v === 2) !== info.repeat) tell('repeat'); if (v !== 2 && !!v !== info.autoplay) tell('autoplay'); }} />
      </Sheet>}
    </div>
  );
}
