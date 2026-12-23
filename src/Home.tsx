// The way in: a gate that opens when the library is loaded, and the hall behind it with a door for
// each part of the library. Which gate and hall depends on the world (worlds.ts). Only drawings here, never covers, so
// starting Hizou doesn't show what's in it.
import { invoke } from '@tauri-apps/api/core';
import React, { useEffect, useMemo, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { many, type Library, type View } from './model';
import { useUpdateCheck, type Say, type Update } from './Panels';
import { still } from './motion';
import { lock } from './locks';
import { Button, cx, Icon } from './ui';
import { gate, palette, scene, THINGS, worldOf } from './worlds';
import './styles/home.css';
import './styles/locks.css';

/** Markup from worlds.js, drawn once per world. */
export const Drawn = React.memo(({ className, html }: { className: string; html: string }) => <div className={className} aria-hidden="true" dangerouslySetInnerHTML={{ __html: html }} />);

/* ---------- the gate ---------- */
export const Gate = ({ open, slam, look }: { open: boolean; slam: boolean; look: string }) => {
  const world = worldOf(look);
  const html = useMemo(() => ({ __html: gate(world) }), [world]);
  return <div className={cx('wg', 'w-' + world, open && 'open', slam && 'slam')} data-theme={look} aria-hidden="true" dangerouslySetInnerHTML={html} />;
};

/** The lock on it, when Hizou has a password. It lets go first, and then `enter` opens the gate. */
export const Lock = ({ look, enter, finger }: { look: string; enter: () => void; /** On the phone: `now` asks by itself, once. */ finger?: { now: boolean } }) => {
  const world = worldOf(look), field = useRef<HTMLInputElement>(null);
  const html = useMemo(() => ({ __html: lock(world) }), [world]);
  const [state, setState] = useState<'' | 'busy' | 'no' | 'ok'>(''), [note, setNote] = useState(''), tries = useRef(0);
  useEffect(() => {
    // Wherever you click or whatever you type, it goes in the field.
    const back = () => field.current?.focus();
    if (!finger) { back(); addEventListener('focus', back); }
    addEventListener('click', back);
    return () => { removeEventListener('focus', back); removeEventListener('click', back); };
  }, []);
  const touch = () => {
    if (state === 'ok') return;
    setNote('');
    invoke('finger_enter').then(() => { setState('ok'); setTimeout(enter, still() ? 0 : 480); }, (x) => { if (x) { setState('no'); setNote(String(x)); } });
  };
  const asked = useRef(!finger?.now);
  useEffect(() => {
    if (!finger) return;
    const see = () => { if (document.hidden) asked.current = false; else if (!asked.current) { asked.current = true; touch(); } };
    see(); document.addEventListener('visibilitychange', see);
    return () => document.removeEventListener('visibilitychange', see);
  }, []);
  const open = (e: React.FormEvent) => {
    e.preventDefault();
    const password = field.current!.value;
    if (!password || state === 'busy' || state === 'ok') return;
    setState('busy');
    invoke('gate_enter', { password }).then(() => { setState('ok'); setNote(''); setTimeout(enter, still() ? 0 : 480); }, (x) => {
      setState('no'); setNote(++tries.current > 1 && !/Wait|library/.test(String(x)) ? `${x} The recovery key works too.` : String(x)); field.current!.select();
    });
  };
  return (
    <><form className={cx('wl', 'w-' + world, (state === 'no' || state === 'ok') && state)} data-theme={look} onSubmit={open} onAnimationEnd={(e) => { if (e.animationName === 'wl-no') setState(''); }}>
      <div className="wl-hang" aria-hidden="true" dangerouslySetInnerHTML={html} />
      <div className="wl-in"><label htmlFor="wl-field">Password</label>
        <input ref={field} id="wl-field" type="password" autoFocus={!finger} autoComplete="off" spellCheck={false} onChange={() => setNote('')} />
        <button type="submit" aria-label="Open the gates" disabled={state === 'busy'}><Icon name="next" /></button><p role="alert">{note}</p></div>
    </form>
    {finger && state !== 'ok' && <Button className="wl-finger" icon="finger" onClick={(e) => { e.stopPropagation(); touch(); }}>Use your fingerprint</Button>}</>
  );
};

/* ---------- the hall ---------- */
const { tape, picture, books, box, reel, heart, glass, label } = THINGS;
type Thing = typeof tape;
type Door = { to: View; sign: string; name: string; things: Thing[]; n: (lib: Library) => string };
export const inView = (lib: Library, f: (r: Library['rows'][number]) => unknown) => lib.rows.reduce((n, r) => n + (r.main && !r.missing && f(r) ? 1 : 0), 0);
export const DOORS: Door[] = [
  { to: { t: 'videos' }, sign: '映', name: 'Videos', things: [reel, tape], n: (l) => inView(l, (r) => r.video).toLocaleString() },
  { to: { t: 'images' }, sign: '画', name: 'Images', things: [picture], n: (l) => inView(l, (r) => !r.video).toLocaleString() },
  { to: { t: 'continue' }, sign: '続', name: 'Continue watching', things: [glass, tape], n: (l) => inView(l, (r) => r.resume > 5 && (!r.dur || r.resume < r.dur * 0.95)).toLocaleString() },
  { to: { t: 'favorites' }, sign: '宝', name: 'Favorites', things: [heart, box], n: (l) => inView(l, (r) => r.fav).toLocaleString() },
  { to: { t: 'folders' }, sign: '棚', name: 'Folders', things: [books, box], n: (l) => [...l.folders.values()].filter((f) => f.videos + f.images > 0).length.toLocaleString() },
  { to: { t: 'tags' }, sign: '札', name: 'Tags', things: [label], n: (l) => l.tags.filter((t) => t.n > 0).length.toLocaleString() },
];

/** The shelves behind a door. */
export const inside = (things: Thing[], i: number, pairs: string[][]) => `<svg class="hm-inside" viewBox="0 0 160 320" preserveAspectRatio="xMidYMax slice">${[0, 1, 2, 3].map((row) => `<rect y="${72 + row * 80}" width="160" height="8" class="ws-plank"/>${
  [-50, 0, 50].map((x, col) => { const [a, b] = pairs[((row * 3 + col) * 5 + i) % pairs.length]; return `<g transform="translate(${80 + x} ${72 + row * 80})">${things[(row + col) % things.length](a, b)}</g>`; }).join('')}`).join('')}</svg>`;

export function Home({ lib, lit, world, worlds, surprise, asking, unlock, work, update, setUpdate, go, leave, say }: {
  world: string; worlds: (x: number, y: number) => void; surprise: () => void;
  /** The PIN box or a menu is open in front of the hall. */
  asking: boolean; unlock: () => void;
  /** Null while it loads: the hall is there at once, the counts follow. */
  lib: Library | null; lit: boolean; work: string; update: Update | null; setUpdate: (u: Update) => void; go: (v: View) => void; leave: () => void; say: Say;
}) {
  const hall = useRef<HTMLDivElement>(null);
  const [into, setInto] = useState(-1);
  const counts = useMemo(() => DOORS.map((d) => (lib ? d.n(lib) : '')), [lib]);
  // A door chosen before the library is in: walked through as soon as it is.
  const [wanted, setWanted] = useState(-1);
  const shelves = useMemo(() => DOORS.map((d, i) => inside(d.things, i, palette(world))), [world]);
  const place = useMemo(() => scene(world), [world]);
  const update_ = useUpdateCheck(setUpdate, say);
  const doors = () => [...(hall.current?.querySelectorAll<HTMLButtonElement>('.hm-door') ?? [])];

  /** Walks up to a door and through it. */
  const enter = (i: number) => {
    if (into >= 0) return;
    if (!lib) return setWanted(i);
    setInto(i);
    if (still()) { go(DOORS[i].to); return leave(); }
    const r = doors()[i].querySelector('.hm-frame')!.getBoundingClientRect();
    document.documentElement.style.setProperty('--door', `${r.left + r.width / 2}px ${r.top + r.height / 2}px`);
    // Once the door is moving: sorting a huge gallery would hold up its start.
    setTimeout(() => go(DOORS[i].to), 90);
    // Then the hall becomes a single picture that rushes past (styles/home.css). Zooming the hall itself
    // would have it drawn again and again at 4K.
    setTimeout(() => document.startViewTransition(() => flushSync(leave)), 360);
  };
  useEffect(() => { if (lib && wanted >= 0) { setWanted(-1); enter(wanted); } }, [lib]);
  useEffect(() => {
    // The library is right behind this, so keys stop here. F9 and the browser keys App switches off go on.
    const key = (e: KeyboardEvent) => {
      if (asking) return;
      if (/^F\d/.test(e.key) || (e.ctrlKey && 'rpgju'.includes(e.key))) return;
      e.stopImmediatePropagation();
      if (e.ctrlKey || e.altKey) { if (e.key !== 'F4') e.preventDefault(); return; }
      const n = Number(e.key), all = doors(), at = all.indexOf(document.activeElement as HTMLButtonElement);
      if (n >= 1 && n <= DOORS.length) enter(n - 1);
      else if ((e.key === 'r' || e.key === 'R') && into < 0) surprise();
      else if (e.key === 'Escape' && into < 0 && lib) leave();
      else if (e.key === 'ArrowRight' || e.key === 'ArrowDown') { e.preventDefault(); all[(at + 1) % all.length].focus(); }
      else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') { e.preventDefault(); all[((at < 0 ? 0 : at) + all.length - 1) % all.length].focus(); }
    };
    addEventListener('keydown', key, true);
    return () => removeEventListener('keydown', key, true);
  });

  return (
    <div ref={hall} className={cx('hm', 'w-' + world, lit && 'lit', into >= 0 && 'going')}>
      <div className="hm-wall"><Drawn className="ws" html={place} /><div className="hm-dim" /></div>
      {world === 'dark' && <div className="hm-light" />}
      <nav className="hm-doors" aria-label="Where to?">
        {DOORS.map((d, i) => (
          <button key={d.sign} type="button" className={cx('hm-door', (into === i || wanted === i) && 'on')} style={{ '--n': i } as React.CSSProperties} onClick={() => enter(i)}>
            <span className="hm-plate"><b>{d.name}</b><em>{counts[i]}</em></span>
            <span className="hm-frame" aria-hidden="true"><Drawn className="hm-shelf" html={shelves[i]} /><span className="hm-glow" />
              <span className="hm-leaf hm-leaf-l"><b>{d.sign}</b><i /></span><span className="hm-leaf hm-leaf-r"><b>{d.sign}</b><i /></span></span>
          </button>))}
      </nav>
      <footer className="hm-floor">
        <div><h1>Where to?</h1><p role="status">{work || (lib ? `${many(inView(lib, () => true), 'file')} in your library` : 'Opening your library…')}</p></div>
        <Button icon="dice" title="Opens something at random (R)" onClick={surprise}>Surprise me</Button>
        <Button icon="image" aria-haspopup="menu" onClick={(e) => { const r = e.currentTarget.getBoundingClientRect(); worlds(r.left, r.top - 372); }}>Change world</Button>
        {lib?.locked && lib.hasPin && <Button icon="lock" onClick={unlock}>Unlock private folders</Button>}
        {update && <div className="hm-update"><p role="status">{update.ready ? `Hizou ${update.ready} is ready. You have ${update.current}.` : `Hizou ${update.current}${update_.state === 'done' ? ' is the newest version' : ''}`}</p>
          {update.ready ? <Button variant="primary" onClick={() => invoke('install_update').catch(say)}>Update to {update.ready}</Button>
            : <Button disabled={update_.state === 'checking'} onClick={update_.check}>{update_.state === 'checking' ? 'Checking…' : 'Check for updates'}</Button>}</div>}
      </footer>
    </div>
  );
}
