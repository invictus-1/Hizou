// The way in: two big doors that open when the library is loaded, and the hall behind them with a
// door for each part of it. Same storehouse as the installer. Only drawings here, never covers, so
// starting Hizou doesn't show what's in it.
import { invoke } from '@tauri-apps/api/core';
import React, { useEffect, useMemo, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { many, type Library, type View } from './model';
import { useUpdateCheck, type Say, type Update } from './Panels';
import { Button, cx } from './ui';
import './styles/home.css';

export const still = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

/* ---------- what's on the shelves ---------- */
const JADE = '#3fd6b0', PINE = '#1f7f6c', CREAM = '#e9e4d0', SLATE = '#5c7a80', DEEP = '#2f4d54', BRASS = '#c9a86a', INK = '#0a1012';
type Thing = (a: string, b: string) => React.ReactNode;
// Each is drawn standing on y = 0.
const tape: Thing = (a, b) => <><rect x="-23" y="-30" width="46" height="30" rx="4" fill={a} /><rect x="-16" y="-23" width="32" height="13" rx="6.5" fill={INK} /><circle cx="-9" cy="-16.5" r="3.5" fill={b} /><circle cx="9" cy="-16.5" r="3.5" fill={b} /></>;
const picture: Thing = (a, b) => <><rect x="-21" y="-46" width="42" height="46" rx="2" fill={a} /><rect x="-16" y="-41" width="32" height="36" fill={INK} /><path d="M-16-5v-9l10-11 9 10 5-5 8 8v7z" fill={b} /><circle cx="7" cy="-32" r="3.5" fill={CREAM} /></>;
const books: Thing = (a, b) => <><rect x="-21" y="-44" width="11" height="44" rx="1.5" fill={a} /><rect x="-9" y="-38" width="13" height="38" rx="1.5" fill={b} /><rect x="5" y="-47" width="9" height="47" rx="1.5" fill={CREAM} /><rect x="15" y="-41" width="7" height="41" rx="1.5" fill={a} /></>;
const box: Thing = (a, b) => <><rect x="-21" y="-28" width="42" height="28" rx="2" fill={a} /><rect x="-23" y="-35" width="46" height="10" rx="2" fill={a} /><path d="M-23-25h46" stroke={INK} strokeOpacity=".35" strokeWidth="1.5" /><rect x="-3" y="-35" width="6" height="35" fill={b} /></>;
const reel: Thing = (a, b) => <><circle cy="-23" r="23" fill={a} /><circle cy="-23" r="4" fill={INK} />{[0, 1, 2, 3, 4].map((n) => <circle key={n} cx={Math.sin(n * 1.2566) * 13} cy={-23 - Math.cos(n * 1.2566) * 13} r="5" fill={INK} />)}<circle cy="-23" r="21.5" fill="none" stroke={b} strokeWidth="2" /></>;
const heart: Thing = (a, b) => <><rect x="-22" y="-9" width="44" height="9" rx="2" fill={b} /><path d="M0-11C-10-19-20-27-20-37a10 10 0 0 1 20-5 10 10 0 0 1 20 5C20-27 10-19 0-11z" fill={a} /></>;
const glass: Thing = (a, b) => <><path d="M-13-42h26L2-23 13-4h-26L-2-23z" fill={a} fillOpacity=".45" /><path d="M-8-33H8L0-23zM-11-5h22L0-14z" fill={b} /><rect x="-18" y="-47" width="36" height="6" rx="2" fill={b} /><rect x="-18" y="-6" width="36" height="6" rx="2" fill={b} /></>;
// A wooden tag on its cord, hanging from the shelf above.
const label: Thing = (a, b) => <><path d="M0-70v22" stroke={b} strokeWidth="2.5" /><path d="M-19-40L0-52l19 12v30h-38z" fill={a} /><circle cy="-42" r="3" fill={INK} /><path d="M-10-29h20M-10-21h13" stroke={INK} strokeOpacity=".5" strokeWidth="2.5" /></>;
const PAIRS = [[JADE, CREAM], [SLATE, JADE], [CREAM, PINE], [PINE, BRASS], [DEEP, JADE], [BRASS, DEEP]];
const ALL = [tape, picture, books, box, reel];

/** The back wall, above the doors. */
const Shelves = React.memo(() => {
  const out: React.ReactNode[] = [];
  let n = 0;
  [88, 176, 264].forEach((y, row) => {
    out.push(<rect key={y} x="0" y={y - 8} width="1276" height="8" className="hm-plank" />);
    for (let col = 0; col < 22; col++) {
      const x = 29 + col * 58, [a, b] = PAIRS[(n * 5 + row) % PAIRS.length];
      n++;
      if (Math.abs(x - 638) < 90) continue; // the lantern hangs here
      out.push(<g key={`${row} ${col}`} transform={`translate(${x} ${y - 8})`}><g className="hm-thing" style={{ transitionDelay: `${Math.round(Math.hypot(x - 638, y - 200) * 1.3)}ms` }}>{ALL[(n * 3 + row * 2) % ALL.length](a, b)}</g></g>);
    }
  });
  return <svg className="hm-shelves" viewBox="0 0 1276 264" preserveAspectRatio="xMidYMax slice" aria-hidden="true">{out}</svg>;
});

/* ---------- the big doors ---------- */
export const Gate = ({ open }: { open: boolean }) => (
  <div className={cx('hm-gate', open && 'open')} aria-hidden="true">
    <div className="hm-big hm-big-l"><b>秘</b><i /></div><div className="hm-big hm-big-r"><b>蔵</b><i /></div>
  </div>
);

/* ---------- the hall ---------- */
type Door = { to: View; sign: string; name: string; things: Thing[]; n: (lib: Library) => string };
const inView = (lib: Library, f: (r: Library['rows'][number]) => unknown) => lib.rows.reduce((n, r) => n + (r.main && !r.missing && f(r) ? 1 : 0), 0);
const DOORS: Door[] = [
  { to: { t: 'videos' }, sign: '映', name: 'Videos', things: [reel, tape], n: (l) => inView(l, (r) => r.video).toLocaleString() },
  { to: { t: 'images' }, sign: '画', name: 'Images', things: [picture], n: (l) => inView(l, (r) => !r.video).toLocaleString() },
  { to: { t: 'continue' }, sign: '続', name: 'Continue watching', things: [glass, tape], n: (l) => inView(l, (r) => r.resume > 5 && (!r.dur || r.resume < r.dur * 0.95)).toLocaleString() },
  { to: { t: 'favorites' }, sign: '宝', name: 'Favorites', things: [heart, box], n: (l) => inView(l, (r) => r.fav).toLocaleString() },
  { to: { t: 'folders' }, sign: '棚', name: 'Folders', things: [books, box], n: (l) => [...l.folders.values()].filter((f) => f.videos + f.images > 0).length.toLocaleString() },
  { to: { t: 'tags' }, sign: '札', name: 'Tags', things: [label], n: (l) => l.tags.filter((t) => t.n > 0).length.toLocaleString() },
];

const Inside = ({ things, at }: { things: Thing[]; at: number }) => (
  <svg className="hm-inside" viewBox="0 0 160 320" preserveAspectRatio="xMidYMax slice">
    {[0, 1, 2, 3].map((row) => <g key={row}><rect y={72 + row * 80} width="160" height="8" fill="#37565b" />
      {[-50, 0, 50].map((x, col) => { const n = row * 3 + col, [a, b] = PAIRS[(n * 5 + at) % PAIRS.length]; return <g key={x} transform={`translate(${80 + x} ${72 + row * 80})`}>{things[(row + col) % things.length](a, b)}</g>; })}</g>)}
  </svg>
);

export function Home({ lib, lit, asking, unlock, work, update, setUpdate, go, leave, say }: {
  /** The PIN box is open in front of the hall. */
  asking: boolean; unlock: () => void;
  lib: Library; lit: boolean; work: string; update: Update | null; setUpdate: (u: Update) => void; go: (v: View) => void; leave: () => void; say: Say;
}) {
  const hall = useRef<HTMLDivElement>(null);
  const [into, setInto] = useState(-1);
  const counts = useMemo(() => DOORS.map((d) => d.n(lib)), [lib]);
  const update_ = useUpdateCheck(setUpdate, say);
  const doors = () => [...(hall.current?.querySelectorAll<HTMLButtonElement>('.hm-door') ?? [])];

  /** Walks up to a door and through it. */
  const enter = (i: number) => {
    if (into >= 0) return;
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
  useEffect(() => {
    // The library is right behind this, so keys stop here. F9 and the browser keys App switches off go on.
    const key = (e: KeyboardEvent) => {
      if (asking) return;
      if (/^F\d/.test(e.key) || (e.ctrlKey && 'rpgju'.includes(e.key))) return;
      e.stopImmediatePropagation();
      if (e.ctrlKey || e.altKey) { if (e.key !== 'F4') e.preventDefault(); return; }
      const n = Number(e.key), all = doors(), at = all.indexOf(document.activeElement as HTMLButtonElement);
      if (n >= 1 && n <= DOORS.length) enter(n - 1);
      else if (e.key === 'Escape' && into < 0) leave();
      else if (e.key === 'ArrowRight' || e.key === 'ArrowDown') { e.preventDefault(); all[(at + 1) % all.length].focus(); }
      else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') { e.preventDefault(); all[((at < 0 ? 0 : at) + all.length - 1) % all.length].focus(); }
    };
    addEventListener('keydown', key, true);
    return () => removeEventListener('keydown', key, true);
  });

  return (
    <div ref={hall} className={cx('hm', lit && 'lit', into >= 0 && 'going')}>
      <div className="hm-wall"><Shelves />
        <svg className="hm-lantern" viewBox="-60 0 120 150" preserveAspectRatio="xMidYMax meet" aria-hidden="true"><g>
          <path d="M0-900V52" stroke="#4d6468" strokeWidth="2" /><rect x="-16" y="50" width="32" height="7" rx="2" fill={BRASS} /><rect className="hm-paper" x="-27" y="57" width="54" height="66" rx="20" />
          <path d="M-25 73h50M-27 90h54M-25 107h50" stroke={INK} strokeOpacity=".22" strokeWidth="1.5" /><rect x="-16" y="123" width="32" height="7" rx="2" fill={BRASS} /><path d="M0 130v16" stroke={JADE} strokeWidth="3" strokeLinecap="round" /></g></svg>
      </div>
      <div className="hm-light" />
      <nav className="hm-doors" aria-label="Where to?">
        {DOORS.map((d, i) => (
          <button key={d.sign} type="button" className={cx('hm-door', into === i && 'on')} style={{ '--n': i } as React.CSSProperties} onClick={() => enter(i)}>
            <span className="hm-plate"><b>{d.name}</b><em>{counts[i]}</em></span>
            <span className="hm-frame" aria-hidden="true"><Inside things={d.things} at={i} /><span className="hm-glow" />
              <span className="hm-leaf hm-leaf-l"><b>{d.sign}</b><i /></span><span className="hm-leaf hm-leaf-r"><b>{d.sign}</b><i /></span></span>
          </button>))}
      </nav>
      <footer className="hm-floor">
        <div><h1>Where to?</h1><p role="status">{work || `${many(inView(lib, () => true), 'file')} in the storehouse`}</p></div>
        {lib.locked && lib.hasPin && <Button icon="lock" onClick={unlock}>Unlock private folders</Button>}
        {update && <div className="hm-update"><p role="status">{update.ready ? `Hizou ${update.ready} is ready. You have ${update.current}.` : `Hizou ${update.current}${update_.state === 'done' ? ' is the newest version' : ''}`}</p>
          {update.ready ? <Button variant="primary" onClick={() => invoke('install_update').catch(say)}>Update to {update.ready}</Button>
            : <Button disabled={update_.state === 'checking'} onClick={update_.check}>{update_.state === 'checking' ? 'Checking…' : 'Check for updates'}</Button>}</div>}
      </footer>
    </div>
  );
}
