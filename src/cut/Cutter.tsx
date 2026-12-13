// Cutting a video, on the PC and the phone: keep a part or cut one out, turn it, take the sound away,
// and save a moment as a picture. The video is played by Hizou's own engine (player.rs) in the place this
// page gives it. Nothing is made again, so the pictures stay exactly as good as they were, but a video can
// only be cut where it has a whole picture: the handles jump to the nearest of those places (cut.rs).
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { label, type Row } from '../model';
import { sheetOf, shotsOf, type Shot } from '../Panels';
import { useBack } from '../phone/back';
import { Button, cx, Dialog, Icon, IconButton } from '../ui';
import { exact, partsOf, settle, type Look, type Point } from './cut';

type Time = { pos: number | null; paused: boolean; end: boolean; busy: boolean };
type Hand = 'a' | 'b';

const tell = (what: string, value = 0) => invoke('cut_do', { what, value }).catch(() => {});

export function Cutter({ row, phone, onClose, onSaving, say }: { row: Row; phone?: boolean; onClose: () => void; /** It's being made. */ onSaving: () => void; say: (t: unknown) => void }) {
  const [look, setLook] = useState<Look | null>(null);
  /** Microseconds. `b` at the very end means all the rest. */
  const [a, setA] = useState(0), [b, setB] = useState(0);
  /** The part between the handles is cut out instead of kept. */
  const [out, setOut] = useState(false);
  const [turn, setTurn] = useState(0), [mute, setMute] = useState(false);
  const [time, setTime] = useState<Time>({ pos: 0, paused: true, end: false, busy: true });
  const [shots, setShots] = useState<Shot[]>([]);
  const [saving, setSaving] = useState(false), [leaving, setLeaving] = useState(false), [taking, setTaking] = useState(false);
  const first = look?.points.find((p) => p.start)?.at ?? 0, dur = look?.dur ?? 0;
  const trimmed = a > first || b < dur, dirty = !!look && (out ? a > first || b < dur : trimmed || turn !== 0 || mute);
  const parts = look ? partsOf(row.id, { first, dur, a, b, out }) : [];
  const left = parts.reduce((n, p) => n + (p.to ?? dur) - p.from, 0);

  // The video: looked at first, so one that can't be cut says so at once.
  useEffect(() => {
    let on = true;
    (async () => {
      const l = await invoke<Look>('cut_look', { id: row.id });
      const start = l.points.find((p) => p.start);
      if (!start || l.dur <= 0) throw "Hizou can't cut this video.";
      if (!on) return;
      setLook(l); setA(start.at); setB(l.dur);
      await invoke('cut_open', { id: row.id });
      if (!on) return tell('close');
      // Where it goes was said before it was open, and nobody listened.
      dispatchEvent(new Event('resize'));
    })().catch((e) => { if (on) { say(e); onClose(); } });
    if (row.media & 4) shotsOf(row.item, row.modified).then((s) => on && setShots(s), () => {});
    return () => { on = false; tell('close'); };
  }, [row.id]);

  // Where the video goes: the player draws it there, over the page on the PC and behind it on the phone.
  const stage = useRef<HTMLDivElement>(null), hidden = leaving;
  useLayoutEffect(() => {
    if (!look) return;
    const el = stage.current!, see = () => {
      const r = el.getBoundingClientRect(), pad = phone ? 0 : 12;
      const at = hidden ? [0, 0, 0, 0] : [(r.x + pad) / innerWidth, (r.y + pad) / innerHeight, (r.width - 2 * pad) / innerWidth, (r.height - 2 * pad) / innerHeight];
      invoke('cut_place', { at }).catch(() => {});
    };
    see();
    const o = new ResizeObserver(see);
    o.observe(el); addEventListener('resize', see);
    return () => { o.disconnect(); removeEventListener('resize', see); };
  }, [!!look, hidden]);

  const now = useRef({ a, b, out, time, dur, first }); now.current = { a, b, out, time, dur, first };
  const held = useRef<Hand | 'head' | null>(null), sent = useRef(0);
  const seek = (us: number, how: 'seek' | 'scrub' = 'seek') => { const s = Math.max(0, Math.min(now.current.dur, us)) / 1e6; tell(how, s); setTime((t) => ({ ...t, pos: s, end: false })); };

  // While it plays, only what stays is shown.
  useEffect(() => {
    const off = listen<Time>('cut-time', ({ payload: t }) => {
      if (held.current) return;
      setTime((was) => ({ ...t, pos: t.pos ?? was.pos }));
      if (t.paused || t.pos == null || t.busy) return;
      const { a, b, out, dur } = now.current, at = t.pos * 1e6;
      if (out && at >= a && at < b) { if (b >= dur) { tell('pause', 1); seek(a); } else seek(b); }
      if (!out && b < dur && at >= b) tell('pause', 1);
    });
    return () => { off.then((f) => f()); };
  }, []);
  const pos = Math.min(dur, (time.pos ?? 0) * 1e6);
  const toggle = () => {
    if (!time.paused && !time.end) return tell('pause', 1);
    const start = out ? (a > first ? 0 : b) : a;
    if (time.end || (!out && (pos < a - 1000 || pos >= b - 50_000)) || (out && b >= dur && pos >= a - 50_000)) seek(start);
    tell('pause', 0);
  };

  /* ---------- the handles ---------- */
  const line = useRef<HTMLDivElement>(null);
  const placeOf = (e: React.PointerEvent) => { const r = line.current!.getBoundingClientRect(); return Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)) * dur; };
  const ask = (from: number, to: number) => invoke<Point[]>('cut_points', { id: row.id, from: Math.max(0, Math.round(from)), to: Math.round(to) });
  /** Counts what was asked, so a slow answer doesn't move a handle that has gone on since. */
  const turnOf = useRef(0);
  const land = async (hand: Hand, at: number, way: -1 | 0 | 1 = 0) => {
    const mine = ++turnOf.current, n = now.current;
    try {
      const to = await settle(ask, { hand, at, way, out, dur: n.dur, first: n.first, a: n.a, b: n.b });
      if (mine !== turnOf.current) return;
      if (hand === 'a') setA(to); else setB(to);
      // The first picture that stays, or the last one.
      const begins = (hand === 'a') !== out;
      tell('pause', 1);
      seek(begins ? to : to - 40_000);
    } catch (e) { say(e); }
  };
  const grab = (hand: Hand | 'head') => (e: React.PointerEvent) => {
    if (!look || saving || !e.isPrimary) return;
    e.stopPropagation(); e.currentTarget.setPointerCapture(e.pointerId);
    held.current = hand; turnOf.current++;
    if (!time.paused) tell('pause', 1);
    if (hand === 'head') drag(e);
  };
  const drag = (e: React.PointerEvent) => {
    const hand = held.current;
    if (!hand) return;
    let at = placeOf(e);
    if (hand === 'a') { at = Math.max(first, Math.min(at, b - 100_000)); setA(at); }
    if (hand === 'b') { at = Math.min(dur, Math.max(at, a + 100_000)); setB(at); }
    setTime((t) => ({ ...t, pos: at / 1e6, paused: true, end: false }));
    if (performance.now() - sent.current > 90) { sent.current = performance.now(); tell('scrub', at / 1e6); }
  };
  const drop = (e: React.PointerEvent) => {
    const hand = held.current;
    if (!hand) return;
    held.current = null;
    if (hand === 'head') return seek(placeOf(e));
    land(hand, hand === 'a' ? now.current.a : now.current.b);
  };
  const other = async (on: boolean) => {
    if (on === out) return;
    const mine = ++turnOf.current, n = now.current;
    // Cutting out begins with something in the middle, if nothing was chosen yet.
    const fresh = on && n.a <= n.first && n.b >= n.dur;
    const want = fresh ? { a: n.dur / 3, b: (n.dur * 2) / 3 } : { a: n.a, b: n.b };
    setOut(on);
    try {
      const rest = { way: 0 as const, out: on, dur: n.dur, first: n.first };
      const na = await settle(ask, { ...rest, hand: 'a', at: want.a, a: n.first, b: n.dur }), nb = await settle(ask, { ...rest, hand: 'b', at: want.b, a: na, b: n.dur });
      if (mine === turnOf.current) { setA(na); setB(nb); }
    } catch (e) { say(e); }
  };
  const reset = () => { turnOf.current++; setA(first); setB(dur); setOut(false); setMute(false); tell('mute', 0); setTurn(0); tell('turn', 0); seek(first); };
  const spin = (by: number) => { const t = (turn + by + 4) % 4; setTurn(t); tell('turn', t); };
  const quiet = () => { setMute(!mute); tell('mute', mute ? 0 : 1); };

  const frame = async () => {
    if (taking) return;
    setTaking(true); tell('pause', 1);
    try { say(`Saved ${await invoke<string>('cut_frame', { id: row.id, at: time.pos ?? 0 })} beside the video.`); } catch (e) { say(e); }
    setTaking(false);
  };
  const save = async (replace: boolean) => {
    if (!dirty || saving || !parts.length) return;
    setSaving(true);
    try { await invoke('cut_save', { wish: { parts, turn, mute, replace } }); onSaving(); onClose(); } catch (e) { say(e); setSaving(false); }
  };
  const leave = () => { if (saving) return; if (dirty) setLeaving(true); else onClose(); };
  useBack(phone && (() => (leaving ? setLeaving(false) : leave())));

  const keys = useRef<(e: KeyboardEvent) => void>(() => {});
  keys.current = (e) => {
    if (leaving || !look) return;
    const on = (e.target as HTMLElement), k = e.key.toLowerCase(), hand = on.dataset?.hand as Hand | undefined;
    if (e.key === 'Escape') leave();
    else if (e.ctrlKey && k === 's') save(false);
    else if (e.ctrlKey || e.altKey) return;
    else if (hand && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) land(hand, hand === 'a' ? a : b, e.key === 'ArrowLeft' ? -1 : 1);
    else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') seek(pos + (e.key === 'ArrowLeft' ? -1 : 1) * (e.shiftKey ? 10e6 : 1e6));
    else if (e.key === 'Home') seek(0);
    else if (e.key === 'End') seek(dur);
    else if (k === ' ' && on.tagName !== 'BUTTON') toggle();
    else if (k === 'i') land('a', Math.min(pos, b - 100_000));
    else if (k === 'o') land('b', Math.max(pos, a + 100_000));
    else if (k === 'r' && look.turns) spin(e.shiftKey ? -1 : 1);
    else return;
    e.preventDefault(); e.stopPropagation();
  };
  useEffect(() => {
    if (phone) return;
    const k = (e: KeyboardEvent) => keys.current(e);
    addEventListener('keydown', k, true);
    return () => removeEventListener('keydown', k, true);
  }, []);

  const pc = (us: number) => (dur ? Math.max(0, Math.min(100, (us / dur) * 100)) : 0);
  const handle = (hand: Hand, at: number, name: string) => (
    <div className={cx('hz-cut-hand', hand)} data-hand={hand} role="slider" tabIndex={0} aria-label={name} aria-valuemin={0} aria-valuemax={Math.round(dur / 1e6)} aria-valuenow={Math.round(at / 1e6)} aria-valuetext={exact(at)}
      style={{ left: `${pc(at)}%` }} onPointerDown={grab(hand)} onPointerMove={drag} onPointerUp={drop} onPointerCancel={drop}><i /></div>
  );
  const names = out ? ['Cut out from', 'Up to'] : ['Begins at', 'Ends at'];
  const step = (hand: Hand, at: number, name: string) => (
    <div className="hz-cut-at"><span>{name}</span><IconButton icon="back" label={`${name}: one place earlier`} disabled={!look || saving} onClick={() => land(hand, at, -1)} /><b>{exact(at)}</b><IconButton icon="next" label={`${name}: one place later`} disabled={!look || saving} onClick={() => land(hand, at, 1)} /></div>
  );
  const playing = !time.paused && !time.end;
  return (
    <div className={cx('hz-cover hz-cutter', phone && 'phone')} role="dialog" aria-label={`Cutting ${label(row)}`}>
      <div className="hz-editor-bar">
        <IconButton icon="close" label={phone ? 'Close' : 'Close (Esc)'} onClick={leave} />
        <span className="hz-editor-name">{label(row)}</span>
        {!phone && <Button disabled={!dirty || saving} title="The video as it was is kept in the Bin for 30 days" onClick={() => save(true)}>Replace</Button>}
        {!phone && <Button variant="primary" icon="check" disabled={!dirty || saving} onClick={() => save(false)}>Save as new clip</Button>}
      </div>
      <div ref={stage} className="hz-cut-stage">{!look && <div className="hz-editor-wait">Opening the video…</div>}</div>
      <div className="hz-cut-deck">
        <div className="hz-cut-row">
          <IconButton icon={playing ? 'pause' : 'play'} label={(playing ? 'Pause' : 'Play what stays') + (phone ? '' : ' (Space)')} disabled={!look} onClick={toggle} />
          <span className="hz-cut-time">{exact(pos)} / {exact(dur)}</span>
          <span className="hz-gap" />
          <span className="hz-cut-left">New length {exact(left)}</span>
          <div className="hz-cut-ways" role="radiogroup" aria-label="What happens to the part between the handles">
            {[false, true].map((w) => <button key={String(w)} type="button" role="radio" aria-checked={out === w} className={cx('hz-ratio', out === w && 'on')} disabled={!look || saving} onClick={() => other(w)}>{w ? 'Cut this part out' : 'Keep this part'}</button>)}
          </div>
        </div>
        <div ref={line} className={cx('hz-cut-line', out && 'out')} onPointerDown={grab('head')} onPointerMove={drag} onPointerUp={drop} onPointerCancel={drop}>
          <Film shots={shots} item={row.item} at={row.modified} dur={dur / 1e6} />
          {out ? <div className="hz-cut-gone" style={{ left: `${pc(a)}%`, width: `${pc(b) - pc(a)}%` }} /> : <><div className="hz-cut-gone" style={{ left: 0, width: `${pc(a)}%` }} /><div className="hz-cut-gone" style={{ left: `${pc(b)}%`, right: 0 }} /></>}
          <div className="hz-cut-part" style={{ left: `${pc(a)}%`, width: `${pc(b) - pc(a)}%` }} />
          <div className="hz-cut-head" style={{ left: `${pc(pos)}%` }} />
          {handle('a', a, out ? 'Where the cut begins' : 'Where the video begins')}
          {handle('b', b, out ? 'Where the cut ends' : 'Where the video ends')}
        </div>
        <div className="hz-cut-row">{step('a', a, names[0])}{step('b', b, names[1])}</div>
        <div className="hz-cut-row hz-cut-tools">
          <button type="button" disabled={!look?.turns || saving} title={look && !look.turns ? "This kind of video can't be turned" : undefined} onClick={() => spin(1)}><Icon name="rotate-right" />Turn{turn ? ` (${turn * 90}°)` : ''}</button>
          <button type="button" aria-pressed={mute} disabled={!look || !look.sounds || saving} title={look && !look.sounds ? 'This video has no sound' : undefined} onClick={quiet}><Icon name={mute ? 'muted' : 'sound'} />{mute ? 'Sound removed' : 'Remove sound'}</button>
          <button type="button" disabled={!look || taking || saving} onClick={frame}><Icon name="camera" />{taking ? 'Saving…' : 'Save this frame'}</button>
          <button type="button" disabled={!dirty || saving} onClick={reset}><Icon name="undo" />Start over</button>
        </div>
        <p className="hz-cut-note">The quality stays exactly as it is. That's why the handles jump to the nearest place where the video can be cut.{first > 50_000 && ` Another app trimmed this video before, so it begins at ${exact(first)}.`} With Replace, the video as it was is kept in the Bin for 30 days.</p>
        {phone && <div className="hz-cut-save"><Button disabled={!dirty || saving} onClick={() => save(true)}>Replace</Button><Button variant="primary" icon="check" disabled={!dirty || saving} onClick={() => save(false)}>Save as new clip</Button></div>}
      </div>
      {leaving && (
        <Dialog title="Leave without saving?" onClose={() => setLeaving(false)}>
          <p>What you chose for {label(row)} will be lost. The video itself doesn't change.</p>
          <div className="hz-row"><Button variant="primary" onClick={() => setLeaving(false)}>Go on cutting</Button><Button variant="danger" onClick={onClose}>Leave</Button></div>
        </Dialog>
      )}
    </div>
  );
}

/** Small pictures along the line, from the ones made for scrubbing. */
const Film = React.memo(function Film({ shots, item, at, dur }: { shots: Shot[]; item: number; at: number; dur: number }) {
  const box = useRef<HTMLDivElement>(null), [w, setW] = useState(0);
  useLayoutEffect(() => { const o = new ResizeObserver(() => setW(box.current?.clientWidth ?? 0)); o.observe(box.current!); return () => o.disconnect(); }, []);
  const s = shots[0], high = 56, wide = s ? (s.w / s.h) * high : 0, n = s && w ? Math.ceil(w / wide) : 0;
  return (
    <div ref={box} className="hz-cut-film" aria-hidden>
      {Array.from({ length: n }, (_, i) => {
        const t = ((i + 0.5) / n) * dur;
        let x = shots[0];
        for (const y of shots) if (y.t <= t) x = y; else break;
        return <span key={i} style={{ width: wide, height: high }}><i style={{ width: x.w, height: x.h, transform: `scale(${high / x.h})`, backgroundImage: `url(${sheetOf(item, at)})`, backgroundPosition: `-${x.x}px -${x.y}px` }} /></span>;
      })}
    </div>
  );
});
