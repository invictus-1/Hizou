// The controls over a video. The video itself is behind the page (MainActivity.kt), which is
// see-through while this is open.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import React, { useEffect, useRef, useState } from 'react';
import { clock, WORDS, type Row } from '../model';
import { hearts } from '../motion';
import { sheetOf, shotsOf, type Shot } from '../Panels';
import { cx, Icon, IconButton, Ticker } from '../ui';
import { useBack } from './back';
import { Choice, Sheet } from './Sheet';

export type Playing = { title: string; plays: number; o: number; index: number; total: number; marks: Array<{ t: number; name: string }>; resumed: boolean; autoplay: boolean };
type Time = { pos: number; dur: number; paused: boolean; end: boolean; busy: boolean; w: number | null; h: number | null; speed: number | null };
type Track = { id: number; type: string; lang?: string; title?: string; selected?: boolean; 'demux-channel-count'?: number };

const tell = (what: string, value?: string | number) => invoke('player_do', { what, value: value == null ? null : String(value) }).catch(() => {});
const SPEEDS: Array<[number, string]> = [[0.5, '0.5×'], [0.75, '0.75×'], [1, '1×'], [1.25, '1.25×'], [1.5, '1.5×'], [2, '2×']];
const trackName = (t: Track, n: number) => [t.title, t.lang && languageOf(t.lang)].filter(Boolean).join(', ') || `Track ${n + 1}`;
const languageOf = (code: string) => { try { return new Intl.DisplayNames(WORDS, { type: 'language' }).of(code) ?? code; } catch { return code; } };

/** The little picture for a moment, above the finger. */
function Peek({ shots, item, at, t }: { shots: Shot[]; item: number; at: number; t: number }) {
  let s = shots[0];
  for (const x of shots) if (x.t <= t) s = x; else break;
  const k = Math.min(150 / s.w, 110 / s.h);
  return <span className="ph-peek" style={{ width: s.w * k, height: s.h * k }}><i style={{ width: s.w, height: s.h, transform: `scale(${k})`, backgroundImage: `url(${sheetOf(item, at)})`, backgroundPosition: `-${s.x}px -${s.y}px` }} /></span>;
}

export function Player({ info, row, favorite, autoTurn }: { info: Playing; row: Row | undefined; favorite: (r: Row) => void; autoTurn: boolean }) {
  const [time, setTime] = useState<Time>({ pos: 0, dur: row?.dur ?? 0, paused: false, end: false, busy: true, w: null, h: null, speed: 1 });
  const [bars, setBars] = useState(true), [more, setMore] = useState(false), [tracks, setTracks] = useState<Track[]>([]), [fill, setFill] = useState(false), [fast, setFast] = useState(false);
  const [drag, setDrag] = useState<number | null>(null), [jump, setJump] = useState(0), [shots, setShots] = useState<Shot[]>([]), [from, setFrom] = useState(false);
  const [way, setWay] = useState<'' | 'wide' | 'tall'>('');
  const t = useRef(time); t.current = time;
  const held = useRef<number | null>(null), sent = useRef(0);
  useBack(() => tell('close'));

  useEffect(() => { const off = listen<Time>('player-time', (e) => { if (held.current == null) setTime(e.payload); }); return () => { off.then((f) => f()); }; }, []);
  // Each video: its little pictures, and the way round it fits best.
  useEffect(() => {
    setShots([]); setFrom(info.resumed); setWay('');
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

  // The line: the place under the finger shows at once, the video follows a few times a second.
  const line = useRef<HTMLDivElement>(null);
  const place = (e: React.PointerEvent) => { const b = line.current!.getBoundingClientRect(); return Math.max(0, Math.min(1, (e.clientX - b.left) / b.width)) * t.current.dur; };
  const scrub = (to: number) => { held.current = to; setDrag(to); if (!shots.length && performance.now() - sent.current > 180) { sent.current = performance.now(); tell('scrub', to.toFixed(2)); } };
  const release = () => { const to = held.current; held.current = null; setDrag(null); if (to != null) seek(to); wake(); };

  // On the picture: a tap for the controls, two at a side to skip, sideways to go through it, holding for double speed.
  const g = useRef({ x: 0, y: 0, t: 0, kind: '' as '' | 'seek' | 'fast' | 'no', pos: 0, timer: 0, tapAt: 0, tapTimer: 0, skip: 0 });
  const down = (e: React.PointerEvent) => {
    const a = g.current;
    if (!e.isPrimary) { clearTimeout(a.timer); a.kind = 'no'; return; }
    e.currentTarget.setPointerCapture(e.pointerId);
    Object.assign(a, { x: e.clientX, y: e.clientY, t: performance.now(), kind: '', pos: t.current.pos });
    a.timer = window.setTimeout(() => { if (!t.current.paused) { a.kind = 'fast'; setFast(true); tell('speed', 2); } }, 480);
  };
  const move = (e: React.PointerEvent) => {
    const a = g.current, dx = e.clientX - a.x;
    if (!e.isPrimary || a.kind === 'fast' || a.kind === 'no') return;
    if (!a.kind) { if (Math.hypot(dx, e.clientY - a.y) < 14) return; clearTimeout(a.timer); a.kind = Math.abs(dx) > Math.abs(e.clientY - a.y) && t.current.dur ? 'seek' : 'no'; }
    // From one side to the other is two minutes, or all of a short one.
    if (a.kind === 'seek') scrub(Math.max(0, Math.min(t.current.dur, a.pos + (dx / innerWidth) * Math.min(120, t.current.dur))));
  };
  const up = (e: React.PointerEvent) => {
    const a = g.current;
    if (!e.isPrimary) return;
    clearTimeout(a.timer);
    if (a.kind === 'fast') { setFast(false); return tell('speed', speed); }
    if (a.kind === 'seek') return release();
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
    <div className={cx('ph-player', !seen && 'bare')} role="dialog" aria-label="Video player">
      <div className="ph-hand" onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up} />
      {jump !== 0 && <div className={cx('ph-jump', jump < 0 ? 'l' : 'r')}><Icon name={jump < 0 ? 'back' : 'next'} size={30} />{Math.abs(jump)} s</div>}
      {fast && <div className="ph-fastnote">2×</div>}
      {drag != null && g.current.kind === 'seek' && <div className="ph-note">{clock(drag)}<em>{drag >= g.current.pos ? '+' : '−'}{clock(Math.abs(drag - g.current.pos))}</em></div>}
      {time.busy && !time.paused && drag == null && <div className="ph-spin" role="status" aria-label="Loading" />}
      <div className="ph-vbar top"><IconButton icon="back" label="Close the video" onClick={() => tell('close')} /><span>{info.title.replace(/\.[^.\s]{2,4}$/, '')}</span>{info.total > 1 && <em>{info.index} / {info.total}</em>}<IconButton icon="settings" label="Speed, sound and subtitles" onClick={openMore} /></div>
      <div className={cx('ph-mid', jump !== 0 && 'away')}>
        {info.total > 1 && <button type="button" className="ph-round" aria-label="The one before" disabled={info.index <= 1} onClick={() => tell('prev')}><Icon name="last" /></button>}
        <button type="button" className="ph-round big" aria-label={time.end ? 'Play again' : time.paused ? 'Play' : 'Pause'} onClick={toggle}><Icon name={time.end ? 'again' : time.paused ? 'play' : 'pause'} /></button>
        {info.total > 1 && <button type="button" className="ph-round" aria-label="The next one" disabled={info.index >= info.total} onClick={() => tell('next')}><Icon name="following" /></button>}</div>
      <div className="ph-low">
        {from && <button type="button" className="ph-pill" onClick={() => { seek(0); setFrom(false); }}>Carried on where you stopped. Start over?</button>}
        <div className="ph-acts">{row && <IconButton icon={row.fav ? 'heart-on' : 'heart'} label={row.fav ? 'Remove from favorites' : 'Add to favorites'} active={row.fav} onClick={() => favorite(row)} />}
          <button type="button" className="ph-o" aria-label="Add one to the O-count" onClick={() => { hearts(); tell('o'); }}>O <Ticker n={info.o} /></button><span />
          <IconButton icon="fill" label={fill ? 'Show the whole picture' : 'Fill the screen'} active={fill} onClick={() => { setFill(!fill); tell('fill', fill ? 'no' : 'yes'); }} />
          <IconButton icon="turn" label="Turn the picture" onClick={turn} /></div>
        <div className="ph-time"><span>{clock(pos)}</span>
          <div ref={line} className="ph-line" role="slider" tabIndex={0} aria-label="Where in the video" aria-valuemin={0} aria-valuemax={Math.round(time.dur)} aria-valuenow={Math.round(pos)} aria-valuetext={clock(pos)}
            onPointerDown={(e) => { g.current.kind = ''; e.currentTarget.setPointerCapture(e.pointerId); scrub(place(e)); }} onPointerMove={(e) => { if (held.current != null) scrub(place(e)); }} onPointerUp={release} onPointerCancel={release}>
            <i style={{ width: `${part}%` }} />{info.marks.map((m) => time.dur > 0 && <u key={m.t} style={{ left: `${(m.t / time.dur) * 100}%` }} />)}<b style={{ left: `${part}%` }} />
            {drag != null && <span className="ph-at" style={{ left: `clamp(75px, ${part}%, calc(100% - 75px))` }}>{shots.length > 0 && row && <Peek {...{ shots }} item={row.item} at={row.modified} t={drag} />}{clock(drag)}</span>}</div>
          <span>{clock(time.dur)}</span></div></div>
      {more && <Sheet title="This video" onClose={() => setMore(false)}>
        <Choice label="Speed" value={speed} options={SPEEDS} onChange={(v) => { setSpeed(v); tell('speed', v); }} />
        {sound.length > 1 && <Choice label="Sound" value={sound.find((x) => x.selected)?.id ?? 0} options={sound.map((x, n) => [x.id, trackName(x, n)])} onChange={(v) => choose('aid', v)} />}
        {subs.length > 0 && <Choice label="Subtitles" value={subs.find((x) => x.selected)?.id ?? 0} options={[[0, 'Off'], ...subs.map((x, n): [number, string] => [x.id, trackName(x, n)])]} onChange={(v) => choose('sid', v)} />}
        {info.marks.length > 0 && <div className="ph-choice"><span>Markers</span><div>{info.marks.map((m) => <button key={m.t} type="button" onClick={() => { seek(m.t); setMore(false); }}>{clock(m.t)} {m.name}</button>)}</div></div>}
        <Choice label="When it ends" value={info.autoplay ? 1 : 0} options={[[0, 'Stop'], [1, 'Play the next one']]} onChange={(v) => { if (!!v !== info.autoplay) tell('autoplay'); }} />
      </Sheet>}
    </div>
  );
}
