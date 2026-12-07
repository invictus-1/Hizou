// The way in: a gate that opens when the library is loaded, and the hall behind it with a door for
// each part of the library. Which gate and hall depends on the world (worlds.ts). Only drawings here, never covers, so
// starting Hizou doesn't show what's in it.
import { invoke } from '@tauri-apps/api/core';
import React, { useEffect, useMemo, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { many, type Library, type View } from './model';
import { useUpdateCheck, type Say, type Update } from './Panels';
import { still } from './motion';
import { Button, cx, Menu, type MenuItem } from './ui';
import { gate, palette, scene, SURPRISE, THINGS, worldOf, WORLDS } from './worlds';
import './styles/home.css';

/** Markup from worlds.js, drawn once per world. */
const Drawn = React.memo(({ className, html }: { className: string; html: string }) => <div className={className} aria-hidden="true" dangerouslySetInnerHTML={{ __html: html }} />);

/* ---------- the gate ---------- */
export const Gate = ({ open, slam, look }: { open: boolean; slam: boolean; look: string }) => {
  const world = worldOf(look);
  const html = useMemo(() => ({ __html: gate(world) }), [world]);
  return <div className={cx('wg', 'w-' + world, open && 'open', slam && 'slam')} data-theme={look} aria-hidden="true" dangerouslySetInnerHTML={html} />;
};

/* ---------- the hall ---------- */
const { tape, picture, books, box, reel, heart, glass, label } = THINGS;
type Thing = typeof tape;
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

/** The shelves behind a door. */
const inside = (things: Thing[], i: number, pairs: string[][]) => `<svg class="hm-inside" viewBox="0 0 160 320" preserveAspectRatio="xMidYMax slice">${[0, 1, 2, 3].map((row) => `<rect y="${72 + row * 80}" width="160" height="8" class="ws-plank"/>${
  [-50, 0, 50].map((x, col) => { const [a, b] = pairs[((row * 3 + col) * 5 + i) % pairs.length]; return `<g transform="translate(${80 + x} ${72 + row * 80})">${things[(row + col) % things.length](a, b)}</g>`; }).join('')}`).join('')}</svg>`;

export function Home({ lib, lit, world, theme, travel, surprise, asking, unlock, work, update, setUpdate, go, leave, say }: {
  world: string; theme: string; travel: (theme: string) => void; surprise: () => void;
  /** The PIN box is open in front of the hall. */
  asking: boolean; unlock: () => void;
  lib: Library; lit: boolean; work: string; update: Update | null; setUpdate: (u: Update) => void; go: (v: View) => void; leave: () => void; say: Say;
}) {
  const hall = useRef<HTMLDivElement>(null);
  const [into, setInto] = useState(-1);
  const counts = useMemo(() => DOORS.map((d) => d.n(lib)), [lib]);
  const shelves = useMemo(() => DOORS.map((d, i) => inside(d.things, i, palette(world))), [world]);
  const place = useMemo(() => scene(world), [world]);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const worlds: MenuItem[] = [...Object.entries<string>(WORLDS).map(([id, name]): MenuItem => ({ icon: theme === id ? 'check' : 'image', label: name, run: () => travel(id) })), '-', { icon: theme === SURPRISE ? 'check' : 'undo', label: 'A different one every time', run: () => travel(SURPRISE) }];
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
      if (asking || menu) return;
      if (/^F\d/.test(e.key) || (e.ctrlKey && 'rpgju'.includes(e.key))) return;
      e.stopImmediatePropagation();
      if (e.ctrlKey || e.altKey) { if (e.key !== 'F4') e.preventDefault(); return; }
      const n = Number(e.key), all = doors(), at = all.indexOf(document.activeElement as HTMLButtonElement);
      if (n >= 1 && n <= DOORS.length) enter(n - 1);
      else if ((e.key === 'r' || e.key === 'R') && into < 0) surprise();
      else if (e.key === 'Escape' && into < 0) leave();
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
          <button key={d.sign} type="button" className={cx('hm-door', into === i && 'on')} style={{ '--n': i } as React.CSSProperties} onClick={() => enter(i)}>
            <span className="hm-plate"><b>{d.name}</b><em>{counts[i]}</em></span>
            <span className="hm-frame" aria-hidden="true"><Drawn className="hm-shelf" html={shelves[i]} /><span className="hm-glow" />
              <span className="hm-leaf hm-leaf-l"><b>{d.sign}</b><i /></span><span className="hm-leaf hm-leaf-r"><b>{d.sign}</b><i /></span></span>
          </button>))}
      </nav>
      <footer className="hm-floor">
        <div><h1>Where to?</h1><p role="status">{work || `${many(inView(lib, () => true), 'file')} in your library`}</p></div>
        <Button icon="dice" title="Opens something at random (R)" onClick={surprise}>Surprise me</Button>
        <Button icon="image" aria-haspopup="menu" onClick={(e) => { const r = e.currentTarget.getBoundingClientRect(); setMenu({ x: r.left, y: r.top - 372 }); }}>Change world</Button>
        {lib.locked && lib.hasPin && <Button icon="lock" onClick={unlock}>Unlock private folders</Button>}
        {update && <div className="hm-update"><p role="status">{update.ready ? `Hizou ${update.ready} is ready. You have ${update.current}.` : `Hizou ${update.current}${update_.state === 'done' ? ' is the newest version' : ''}`}</p>
          {update.ready ? <Button variant="primary" onClick={() => invoke('install_update').catch(say)}>Update to {update.ready}</Button>
            : <Button disabled={update_.state === 'checking'} onClick={update_.check}>{update_.state === 'checking' ? 'Checking…' : 'Check for updates'}</Button>}</div>}
      </footer>
      {menu && <Menu {...menu} items={worlds} onDone={() => setMenu(null)} />}
    </div>
  );
}
