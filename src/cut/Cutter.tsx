// Cutting a video, on the PC and the phone: keep a part or cut one out, turn it, take the sound away,
// and save a moment as a picture. The video is played by Hizou's own engine (player.rs) in the place this
// page gives it. Nothing is made again, so the pictures stay exactly as good as they were, but a video can
// only be cut where it has a whole picture: the handles jump to the nearest of those places (cut.rs).
// The exact picture, cropping, speed, volume and a smaller size (Tools.tsx) need it made again (make.rs).
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { label, type Row } from '../model';
import { sheetOf, shotsOf, type Shot } from '../Panels';
import { useBack, useEdges } from '../phone/back';
import { Button, cx, Dialog, Icon, IconButton, useOver } from '../ui';
import type { Rect } from '../edit/edit';
import { useKept, type CutSteps } from '../kept';
import { leaveNow, useUnsaved } from '../unsaved';
import { exact, partsOf, settle, type Look, type Point } from './cut';
import { Chips, Colours, CropPart, lostColours, SIZES, SPEEDS, stopped, times, turnRect, type Change, type Lost } from './Tools';
import { gap, sentences, tr } from '../words';

type Time = { pos: number | null; paused: boolean; end: boolean; busy: boolean; fps?: number | null };
type Tool = 'speed' | 'loud' | 'size';
type Hand = 'a' | 'b';

const tell = (what: string, value = 0) => invoke('cut_do', { what, value }).catch(() => {});

export function Cutter({ row, start: last, phone, onClose, onSaving, say }: { row: Row; /** What was chosen the last time (kept.ts). */ start?: CutSteps; phone?: boolean; onClose: () => void; /** It's being made. */ onSaving: () => void; say: (t: unknown) => void }) {
  const [look, setLook] = useState<Look | null>(null);
  /** Microseconds. `b` at the very end means all the rest. */
  const [a, setA] = useState(0), [b, setB] = useState(0);
  /** The part between the handles is cut out instead of kept. */
  const [out, setOut] = useState(false);
  const [turn, setTurn] = useState(0), [mute, setMute] = useState(false);
  // What the video has to be made again for. `fine`: the handles stay exactly where they're put.
  const [fine, setFine] = useState(false), [crop, setCrop] = useState<Rect | null>(null), [speed, setSpeed] = useState(1), [loud, setLoud] = useState(1), [short, setShort] = useState<number | null>(null);
  const [tool, setTool] = useState<Tool | null>(null), [cropping, setCropping] = useState(false);
  /** Saving it would change its colours, so that's asked first. In the place of the old one? */
  const [colours, setColours] = useState<{ replace: boolean; what: Lost } | null>(null);
  const [time, setTime] = useState<Time>({ pos: 0, paused: true, end: false, busy: true });
  const [shots, setShots] = useState<Shot[]>([]);
  const [saving, setSaving] = useState(false), [leaving, setLeaving] = useState<boolean | 'window'>(false), [taking, setTaking] = useState(false);
  const first = look?.points.find((p) => p.start)?.at ?? 0, dur = look?.dur ?? 0;
  const trimmed = a > first || b < dur, changed = !!crop || speed !== 1 || (loud !== 1 && !mute) || short !== null, again = !!look?.again || fine || changed, dirty = !!look && (changed || (out ? a > first || b < dur : trimmed || turn !== 0 || mute));
  useUnsaved(dirty && !phone, () => setLeaving('window'));
  const kept = useKept('cut', [row.id], dirty ? { a, b, out, turn, mute, fine, crop, speed, loud, short } : null, !!last, phone || !look);
  const parts = look ? partsOf(row.id, { first, dur, a, b, out }) : [];
  const left = parts.reduce((n, p) => n + (p.to ?? dur) - p.from, 0);

  // The video: looked at first, so one that can't be cut says so at once.
  useEffect(() => {
    let on = true;
    (async () => {
      const l = await invoke<Look>('cut_look', { id: row.id });
      const start = l.points.find((p) => p.start);
      if (!start || l.dur <= 0) throw tr("Hizou can't cut this video.");
      if (!on) return;
      let a = last?.a ?? start.at, b = last?.b ?? l.dur;
      // (They may have been written down while a handle was being moved, at no place where it can be cut.)
      if (last && !(l.again || last.fine || last.crop || last.speed !== 1 || (last.loud !== 1 && !last.mute) || last.short !== null)) {
        const rest = { way: 0 as const, out: last.out, dur: l.dur, first: start.at };
        a = await settle(ask, { ...rest, hand: 'a', at: a, a: start.at, b: l.dur });
        if (b < l.dur) b = await settle(ask, { ...rest, hand: 'b', at: b, a, b: l.dur });
        if (!on) return;
      }
      setLook(l); setA(a); setB(b);
      if (last) { setOut(last.out); setTurn(last.turn); setMute(last.mute); setFine(last.fine); setCrop(last.crop); setSpeed(last.speed); setLoud(last.loud); setShort(last.short); }
      await invoke('cut_open', { id: row.id });
      if (!on) return tell('close');
      // Where it goes was said before it was open, and nobody listened.
      dispatchEvent(new Event('resize'));
      // The player shows it as it was left, too.
      if (last) { tell('turn', last.turn); tell('mute', last.mute ? 1 : 0); tell('speed', last.speed); tell('loud', last.loud); if (last.crop) part(last.crop, last.turn); }
    })().catch((e) => { if (on) { say(e); onClose(); } });
    if (row.media & 4) shotsOf(row.item, row.modified).then((s) => on && setShots(s), () => {});
    return () => { on = false; tell('close'); };
  }, [row.id]);

  // Where the video goes: the player draws it there, over the page on the PC and behind it on the phone.
  const stage = useRef<HTMLDivElement>(null), hidden = leaving || cropping || colours !== null;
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

  const now = useRef({ a, b, out, time, dur, first, again }); now.current = { a, b, out, time, dur, first, again };
  const frameLong = 1e6 / (time.fps && time.fps > 1 ? time.fps : 30);
  const held = useRef<Hand | 'head' | null>(null), sent = useRef(0);
  const seek = (us: number, how: 'seek' | 'scrub' = 'seek') => { const s = Math.max(0, Math.min(now.current.dur, us)) / 1e6; tell(how, s); setTime((t) => ({ ...t, pos: s, end: false })); };

  // While it plays, only what stays is shown.
  useEffect(() => {
    const off = listen<Time>('cut-time', ({ payload: t }) => {
      if (held.current) return;
      setTime((was) => ({ ...t, pos: t.pos ?? was.pos, fps: t.fps ?? was.fps }));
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
  const line = useRef<HTMLDivElement>(null), shell = useRef<HTMLDivElement>(null);
  useOver(shell, !phone);
  const placeOf = (e: React.PointerEvent) => { const r = line.current!.getBoundingClientRect(); return Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)) * dur; };
  const ask = (from: number, to: number) => invoke<Point[]>('cut_points', { id: row.id, from: Math.max(0, Math.round(from)), to: Math.round(to) });
  // At the very beginning and end the handles are where Android would go back instead.
  useEdges(phone && !leaving && (() => { const r = line.current!.getBoundingClientRect(); return [[r.top - 20, r.height + 40]]; }));
  /** Counts what was asked, so a slow answer doesn't move a handle that has gone on since. */
  const turnOf = useRef(0);
  const land = async (hand: Hand, at: number, way: -1 | 0 | 1 = 0) => {
    const mine = ++turnOf.current, n = now.current;
    if (n.again) {
      // Any picture will do.
      const to = Math.round(hand === 'a' ? Math.max(n.first, Math.min(at + way * frameLong, n.b - 100_000)) : Math.min(n.dur, Math.max(at + way * frameLong, n.a + 100_000)));
      if (hand === 'a') setA(to); else setB(to);
      tell('pause', 1);
      return seek((hand === 'a') !== out ? to : to - frameLong);
    }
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
    if (n.again) { setA(want.a); setB(want.b); return; }
    try {
      const rest = { way: 0 as const, out: on, dur: n.dur, first: n.first };
      const na = await settle(ask, { ...rest, hand: 'a', at: want.a, a: n.first, b: n.dur }), nb = await settle(ask, { ...rest, hand: 'b', at: want.b, a: na, b: n.dur });
      if (mine === turnOf.current) { setA(na); setB(nb); }
    } catch (e) { say(e); }
  };
  const reset = () => {
    turnOf.current++; setA(first); setB(dur); setOut(false); setMute(false); tell('mute', 0); setTurn(0); tell('turn', 0);
    setFine(false); part(null, 0); pace(1); level(1); setShort(null); setTool(null); seek(first);
  };
  const spin = (by: number) => { const t = (turn + by + 4) % 4; setTurn(t); tell('turn', t); if (crop) part(turnRect(crop, by > 0), t); };
  const part = (c: Rect | null, t: number) => { setCrop(c); invoke('cut_crop', { crop: c && [c.x, c.y, c.w, c.h], turn: t }).catch(() => {}); };
  const pace = (s: number) => { setSpeed(s); tell('speed', s); };
  const level = (v: number) => { setLoud(v); tell('loud', v); };
  // Back to copying: the handles go to places where it can be cut again.
  const wasAgain = useRef(false);
  useEffect(() => {
    if (wasAgain.current && !again && look) (async () => {
      const mine = ++turnOf.current, n = now.current, rest = { way: 0 as const, out: n.out, dur: n.dur, first: n.first };
      try {
        const na = await settle(ask, { ...rest, hand: 'a', at: n.a, a: n.first, b: n.dur }), nb = n.b >= n.dur ? n.dur : await settle(ask, { ...rest, hand: 'b', at: n.b, a: na, b: n.dur });
        if (mine === turnOf.current) { setA(na); setB(nb); }
      } catch (e) { say(e); }
    })();
    wasAgain.current = again;
  }, [again]);
  const quiet = () => { setMute(!mute); tell('mute', mute ? 0 : 1); };

  const frame = async () => {
    if (taking) return;
    setTaking(true); tell('pause', 1);
    try { say(tr('Saved {name} beside the video.', { name: await invoke<string>('cut_frame', { id: row.id, at: time.pos ?? 0 }) })); } catch (e) { say(e); }
    setTaking(false);
  };
  const save = async (replace: boolean, plain = false) => {
    if (!dirty || saving || !parts.length) return;
    setSaving(true); tell('pause', 1);
    const make: Change | null = again ? { crop: crop && [crop.x, crop.y, crop.w, crop.h], speed, volume: loud, short, plain } : null;
    await kept.flush(); // it goes once the video is made
    try { await invoke('cut_save', { wish: { parts, turn, mute, replace, make } }); onSaving(); onClose(); } catch (e) { setSaving(false); const what = lostColours(e); if (what) setColours({ replace, what }); else if (!stopped(e)) say(e); }
  };
  // How big the picture is, turned and cropped.
  const side = look ? (look.turn + turn) % 2 !== 0 : false, full = look ? (side ? { w: look.h, h: look.w } : { w: look.w, h: look.h }) : { w: 16, h: 9 };
  const shortNow = Math.round(Math.min(full.w * (crop?.w ?? 1), full.h * (crop?.h ?? 1))), sizes = SIZES.filter((s) => s < shortNow - 8);
  const lost = look ? (look.subs > 0 ? (look.sounds > 1 ? tr("The new one doesn't have subtitles inside it and all sound but the first track.") : tr("The new one doesn't have subtitles inside it.")) : look.sounds > 1 && tr("The new one doesn't have all sound but the first track.")) : '';
  const open = (t: Tool) => setTool(tool === t ? null : t);
  // While it's only being tried whether it can be made, that can be ended.
  const leave = () => { if (saving) { if (again) invoke('cut_cancel').catch(() => {}); return; } if (dirty) setLeaving(true); else onClose(); };
  useBack(phone && (() => (leaving ? setLeaving(false) : leave())));

  const keys = useRef<(e: KeyboardEvent) => void>(() => {});
  keys.current = (e) => {
    if (cropping && e.key === 'Escape') { setCropping(false); e.preventDefault(); e.stopPropagation(); return; }
    if (leaving || cropping || colours !== null || !look) return;
    const on = (e.target as HTMLElement), k = e.key.toLowerCase(), hand = on.dataset?.hand as Hand | undefined;
    if (e.key === 'Escape') leave();
    else if (e.ctrlKey && k === 's') save(false);
    else if (e.ctrlKey || e.altKey) return;
    else if (on instanceof HTMLInputElement && on.type === 'range' && /^(Arrow|Home|End|Page)/.test(e.key)) return; // the volume's own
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
    <div className={cx('hz-cut-hand', hand)} data-hand={hand} role="slider" tabIndex={0} aria-label={name} aria-valuemin={0} aria-valuemax={Math.round(dur / 1e6)} aria-valuenow={Math.round(at / 1e6)} aria-valuetext={exact(at, again)}
      style={{ left: `${pc(at)}%` }} onPointerDown={grab(hand)} onPointerMove={drag} onPointerUp={drop} onPointerCancel={drop}><i /></div>
  );
  const names = out ? [tr('Cut out from'), tr('Up to')] : [tr('Begins at'), tr('Ends at')];
  const step = (hand: Hand, at: number, name: string) => (
    <div className="hz-cut-at"><span>{name}</span><IconButton icon="back" label={again ? tr('{name}: one picture earlier', { name }) : tr('{name}: one place earlier', { name })} disabled={!look || saving} onClick={() => land(hand, at, -1)} /><b>{exact(at, again)}</b><IconButton icon="next" label={again ? tr('{name}: one picture later', { name }) : tr('{name}: one place later', { name })} disabled={!look || saving} onClick={() => land(hand, at, 1)} /></div>
  );
  const playing = !time.paused && !time.end;
  return (
    <div ref={shell} tabIndex={-1} className={cx('hz-cover hz-cutter', phone && 'phone')} role="dialog" aria-label={tr('Cutting {name}', { name: label(row) })}>
      <div className="hz-editor-bar">
        <IconButton icon="close" label={saving && again ? tr('Stop') : phone ? tr('Close') : tr('Close (Esc)')} onClick={leave} />
        <span className="hz-editor-name">{label(row)}</span>
        {!phone && <Button disabled={!dirty || saving} title={tr('The video as it was is kept in the Bin for 30 days')} onClick={() => save(true)}>{tr('Replace')}</Button>}
        {!phone && <Button variant="primary" icon="check" disabled={!dirty || saving} onClick={() => save(false)}>{saving && again ? tr('Getting ready…') : tr('Save as new clip')}</Button>}
      </div>
      {cropping && <CropPart id={row.id} at={time.pos ?? 0} {...{ turn, crop, phone, say }} size={full} onClose={() => setCropping(false)} onDone={(c) => { part(c, turn); setCropping(false); }} />}
      <div ref={stage} className="hz-cut-stage" hidden={cropping}>{!look && <div className="hz-editor-wait">{tr('Opening the video…')}</div>}</div>
      <div className="hz-cut-deck" hidden={cropping}>
        <div className="hz-cut-row">
          <IconButton icon={playing ? 'pause' : 'play'} label={(playing ? tr('Pause') : tr('Play what stays')) + (phone ? '' : ' (Space)')} disabled={!look} onClick={toggle} />
          <span className="hz-cut-time">{exact(pos, again)} / {exact(dur, again)}</span>
          <span className="hz-gap" />
          <span className="hz-cut-left">{tr('New length {time}', { time: exact(left / speed, again) })}</span>
          <div className="hz-cut-ways" role="radiogroup" aria-label={tr('What happens to the part between the handles')}>
            {[false, true].map((w) => <button key={String(w)} type="button" role="radio" aria-checked={out === w} className={cx('hz-ratio', out === w && 'on')} disabled={!look || saving} onClick={() => other(w)}>{w ? tr('Cut this part out') : tr('Keep this part')}</button>)}
          </div>
        </div>
        <div ref={line} className={cx('hz-cut-line', out && 'out')} onPointerDown={grab('head')} onPointerMove={drag} onPointerUp={drop} onPointerCancel={drop}>
          <Film shots={shots} item={row.item} at={row.modified} dur={dur / 1e6} />
          {out ? <div className="hz-cut-gone" style={{ left: `${pc(a)}%`, width: `${pc(b) - pc(a)}%` }} /> : <><div className="hz-cut-gone" style={{ left: 0, width: `${pc(a)}%` }} /><div className="hz-cut-gone" style={{ left: `${pc(b)}%`, right: 0 }} /></>}
          <div className="hz-cut-part" style={{ left: `${pc(a)}%`, width: `${pc(b) - pc(a)}%` }} />
          <div className="hz-cut-head" style={{ left: `${pc(pos)}%` }} />
          {handle('a', a, out ? tr('Where the cut begins') : tr('Where the video begins'))}
          {handle('b', b, out ? tr('Where the cut ends') : tr('Where the video ends'))}
        </div>
        <div className="hz-cut-row">{step('a', a, names[0])}{step('b', b, names[1])}</div>
        <div className="hz-cut-row hz-cut-tools">
          <button type="button" disabled={!look?.turns || saving} title={look && !look.turns ? tr("This kind of video can't be turned") : undefined} onClick={() => spin(1)}><Icon name="rotate-right" />{tr('Turn')}{turn ? ` (${turn * 90}°)` : ''}</button>
          <button type="button" aria-pressed={mute} disabled={!look || !look.sounds || saving} title={look && !look.sounds ? tr('This video has no sound') : undefined} onClick={quiet}><Icon name={mute ? 'muted' : 'sound'} />{mute ? tr('Sound removed') : tr('Remove sound')}</button>
          <button type="button" aria-pressed={again} disabled={!look || look.again || changed || saving} title={look?.again || changed ? tr('The video is made again anyway, so it can be cut anywhere') : undefined} onClick={() => setFine(!fine)}><Icon name="cut" />{tr('Exact cut')}</button>
          <button type="button" aria-pressed={!!crop} disabled={!look || saving} onClick={() => { tell('pause', 1); setCropping(true); }}><Icon name="crop" />{crop ? tr('Cropped') : tr('Crop')}</button>
          <button type="button" aria-pressed={speed !== 1} aria-expanded={tool === 'speed'} disabled={!look || saving} onClick={() => open('speed')}><Icon name="resume" />{tr('Speed')}{speed !== 1 && ` ${times(speed)}`}</button>
          <button type="button" aria-pressed={loud !== 1 && !mute} aria-expanded={tool === 'loud'} disabled={!look || !look.sounds || mute || saving} onClick={() => open('loud')}><Icon name="sound" />{tr('Volume')}{loud !== 1 && ` ${Math.round(loud * 100)}%`}</button>
          <button type="button" aria-pressed={short !== null} aria-expanded={tool === 'size'} disabled={!look || saving || (!sizes.length && short === null)} title={look && !sizes.length ? tr('This video is small already') : undefined} onClick={() => open('size')}><Icon name="fill" />{short ? tr('Smaller: {short}p', { short }) : tr('Smaller')}</button>
          <button type="button" disabled={!look || taking || saving} onClick={frame}><Icon name="camera" />{taking ? tr('Saving…') : tr('Save this frame')}</button>
          <button type="button" disabled={!dirty || saving} onClick={reset}><Icon name="undo" />{tr('Start over')}</button>
        </div>
        {tool === 'speed' && <Chips label={tr('Speed')} all={SPEEDS} value={speed} name={times} pick={pace} />}
        {tool === 'loud' && !mute && <label className="hz-cut-loud"><span>{tr('Volume')}</span><input type="range" min={0} max={200} step={5} value={Math.round(loud * 100)} onChange={(e) => level(Number(e.target.value) / 100)} /><b>{Math.round(loud * 100)}%</b></label>}
        {tool === 'size' && <Chips label={tr('Size')} all={[null, ...sizes]} value={short} name={(s) => (s === null ? tr('As it is ({shortNow}p)', { shortNow }) : `${s}p`)} pick={setShort} />}
        {again ? <p className="hz-cut-note again"><Icon name="info" /><span>{look?.again ? tr("This kind of video can't be cut as it is, so it's made again.") : tr('For this, the video is made again.')}{gap()}{sentences(tr('That takes longer, and the quality is a little lower.'), lost, tr('With Replace, the video as it was is kept in the Bin for 30 days.'))}</span></p>
        : <p className="hz-cut-note">{sentences(tr("The quality stays exactly as it is. That's why the handles jump to the nearest place where the video can be cut."), first > 50_000 && tr('Another app trimmed this video before, so it begins at {time}.', { time: exact(first) }), tr('With Replace, the video as it was is kept in the Bin for 30 days.'))}</p>}
        {phone && <div className="hz-cut-save"><Button disabled={!dirty || saving} onClick={() => save(true)}>{tr('Replace')}</Button><Button variant="primary" icon="check" disabled={!dirty || saving} onClick={() => save(false)}>{saving && again ? tr('Getting ready…') : tr('Save as new clip')}</Button></div>}
      </div>
      {colours !== null && <Colours what={colours.what} phone={phone} onYes={() => { const r = colours.replace; setColours(null); save(r, true); }} onNo={() => setColours(null)} />}
      {leaving && (
        <Dialog title={tr('Leave without saving?')} onClose={() => setLeaving(false)}>
          <p>{tr("What you chose for {name} will be lost. The video itself doesn't change.", { name: label(row) })}</p>
          <div className="hz-row"><Button variant="primary" autoFocus onClick={() => setLeaving(false)}>{tr('Go on cutting')}</Button><Button variant="danger" onClick={() => kept.done().then(leaving === 'window' ? leaveNow : onClose)}>{leaving === 'window' ? tr('Close Hizou') : tr('Leave')}</Button></div>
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
