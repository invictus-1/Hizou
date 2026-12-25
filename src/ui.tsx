// Small shared pieces, in the suite's look (Gazou's design tokens).
import React, { useLayoutEffect, useRef, useState } from 'react';
import { keys, lang } from './words';

export const cx = (...c: Array<string | false | null | undefined>) => c.filter(Boolean).join(' ');

const C = (x: number, y: number, r: number) => `M${x - r} ${y}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0`;
const HEART = 'M12 20S4 15.2 4 9.4A4.4 4.4 0 0 1 12 6.8 4.4 4.4 0 0 1 20 9.4C20 15.2 12 20 12 20z';
const ICONS = {
  back: ['M14.5 5.5 8 12l6.5 6.5'], next: ['M9.5 5.5 16 12l-6.5 6.5'], down: ['M6 9.5l6 6 6-6'],
  film: ['M3.5 5h17v14h-17z', 'M8 5v14M16 5v14M3.5 9.5H8M3.5 14.5H8M16 9.5h4.5M16 14.5h4.5'],
  image: ['M3.5 5h17v14h-17z', 'M3.5 16l5-5 4 4 2.5-2.5 5.5 5', C(15.5, 9, 1.25)],
  resume: [C(12, 12, 8.5), 'M10 8.5v7l5.5-3.5z'], history: ['M4.5 5v4.5H9', 'M4.9 9.5A8 8 0 1 1 4 13', 'M12 8v4.5l3 2'],
  heart: [HEART], 'heart-on': ['F:' + HEART], folder: ['M3.5 18.5V6a1 1 0 0 1 1-1h4.75l2 2.25h8.25a1 1 0 0 1 1 1V18.5z'],
  stack: ['M12 4 3.5 8.5 12 13l8.5-4.5z', 'M4 12.5l8 4.25 8-4.25', 'M4 16l8 4.25L20 16'], tag: ['M4 4.5h7.5l8.5 8.5-7 7L4.5 11.5z', C(8.5, 8.5, 1)],
  chart: ['M5 19.5V11M12 19.5V4.5M19 19.5V14'], lock: ['M6 11h12v9H6z', 'M8.5 11V8a3.5 3.5 0 0 1 7 0v3'],
  settings: ['M4 7h8.5M17.5 7H20M4 17h2.5M11.5 17H20', C(15, 7, 2.25), C(9, 17, 2.25)], search: [C(10.5, 10.5, 6), 'M15 15l5 5'],
  filter: ['M4 5.5h16l-6.25 7.25V18.5l-3.5 1.5v-7.25z'], grid: ['M4 4h6.5v6.5H4zM13.5 4H20v6.5h-6.5zM4 13.5h6.5V20H4zM13.5 13.5H20V20h-6.5z'],
  flow: ['M4 4h5v6.5H4zM12 4h8v6.5h-8zM4 13.5h8.5V20H4zM15.5 13.5H20V20h-4.5z'],
  list: ['M4 6.5h16M4 12h16M4 17.5h16'], up: ['M12 19V5M6.5 10.5 12 5l5.5 5.5'], downward: ['M12 5v14M6.5 13.5 12 19l5.5-5.5'],
  info: [C(12, 12, 8.5), 'M12 11v5.5M12 7.75v.01'], close: ['M6.5 6.5l11 11M17.5 6.5l-11 11'], play: ['F:M8 5.5v13l10.5-6.5z'],
  plus: ['M12 5v14M5 12h14'], dice: ['M4.5 4.5h15v15h-15z', C(8.75, 8.75, .6), C(15.25, 8.75, .6), C(8.75, 15.25, .6), C(15.25, 15.25, .6)], twins: ['M4 4.5h9.5v11H4z', 'M16 8.5h4v11h-9.5v-1.5'], pause: ['M8.5 5.5v13M15.5 5.5v13'], spark: ['M12 3.5l2 6.5 6.5 2-6.5 2-2 6.5-2-6.5L3.5 12 10 10z'], trash: ['M5 7h14M9.5 7V4.5h5V7M6.5 7l1 12.5h9l1-12.5M10.25 10.5v5.5M13.75 10.5v5.5'], copy: ['M8.5 8.5h11v11h-11z', 'M15.5 8.5v-4h-11v11h4'],
  last: ['M6.5 6v12', 'F:M18.5 6v12l-9-6z'], following: ['M17.5 6v12', 'F:M5.5 6v12l9-6z'], again: ['M19 12a7 7 0 1 1-2.2-5.1', 'M19.5 3.5v4.25h-4.25'],
  fill: ['M14 4.5h5.5V10M10 19.5H4.5V14M19 5l-5.5 5.5M5 19l5.5-5.5'], turn: ['M8.5 3.5h7v12h-7z', 'M4 12.5v4a3.5 3.5 0 0 0 3.5 3.5H13', 'M10.5 17.5 13 20l-2.5 2.5'],
  finger: ['M5.5 8.5A7.5 7.5 0 0 1 19.5 12v2', 'M4.5 12.5a7.5 7.5 0 0 1 .2-1.8', 'M8 19.5c.6-2 .9-4.2.9-7a3.2 3.2 0 0 1 6.4 0c0 3-.2 5.5-.8 8', 'M12.1 12.5c0 3.3-.4 6-1.2 8.5', 'M18.9 17.5c-.1.9-.2 1.7-.4 2.5', 'M5 16.5c.1-.6.2-1.2.2-2'],
  more: ['F:' + C(12, 5.5, 1.6), 'F:' + C(12, 12, 1.6), 'F:' + C(12, 18.5, 1.6)],
  gate: ['M4 20V6.5L12 4l8 2.5V20z', 'M12 4v16', C(9.75, 13, .5), C(14.25, 13, .5)],
  wall: ['M3.5 4.5h17v15h-17z', 'M12 4.5v15M3.5 12h17', 'F:M6.75 6.75v3l2.5-1.5zM15.25 6.75v3l2.5-1.5zM6.75 14.25v3l2.5-1.5zM15.25 14.25v3l2.5-1.5z'],
  tabs: ['M3.5 19V6a1 1 0 0 1 1-1h6l1.5 3.5h7.5a1 1 0 0 1 1 1V19z', 'M13.5 5h6'],
  split: ['M3.5 5h17v14h-17z', 'M12 3v18', 'F:M3.5 5H12v14H3.5z'], columns: ['M3.5 5h7.5v14H3.5zM13 5h7.5v14H13z'], check: ['M5 12.5l4.5 4.5L19 7.5'], external: ['M14 4h6v6M20 4l-8.5 8.5', 'M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5'], undo: ['M9 14 4.5 9.5 9 5', 'M4.5 9.5H15a4.75 4.75 0 0 1 0 9.5h-3.5'],
  // Cutting videos.
  cut: [C(6.5, 6.5, 2.5), C(6.5, 17.5, 2.5), 'M8.6 8 19.5 17.5M8.6 16 19.5 6.5'],
  sound: ['M4 9.5h3.5L12 5.5v13l-4.5-4H4z', 'M15.5 9a4.5 4.5 0 0 1 0 6M18 6.5a8 8 0 0 1 0 11'],
  muted: ['M4 9.5h3.5L12 5.5v13l-4.5-4H4z', 'M15.5 9.5l5 5M20.5 9.5l-5 5'],
  camera: ['M3.5 8h4l1.5-2.5h6L16.5 8h4v11h-17z', C(12, 13.25, 3.25)],
  join: ['M3.5 6.5h7v11h-7z', 'M13.5 6.5h7v11h-7z', 'M8 12h8'],
  // Editing, from Gazou.
  'rotate-left': ['M4.5 4.5v4.5H9', 'M4.9 9A7.75 7.75 0 1 1 4.6 14.6'],
  'rotate-right': ['M19.5 4.5v4.5H15', 'M19.1 9A7.75 7.75 0 1 0 19.4 14.6'],
  'flip-horizontal': ['M12 3.5v17', 'M9 7 4 17h5z', 'M15 7l5 10h-5z'],
  'flip-vertical': ['M3.5 12h17', 'M7 9 17 4v5z', 'M7 15l10 5v-5z'],
  crop: ['M7 3v14h14', 'M3 7h14v14'],
  redo: ['M15 14l4.5-4.5L15 5', 'M19.5 9.5H9a4.75 4.75 0 0 0 0 9.5h3.5'],
  brightness: [C(12, 12, 3.75), 'M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6 7 7M17 17l1.4 1.4M5.6 18.4 7 17M17 7l1.4-1.4'],
  contrast: [C(12, 12, 8.5), 'F:M12 3.5a8.5 8.5 0 0 1 0 17z'],
  saturation: ['M12 3.5s6.25 6.6 6.25 10.75a6.25 6.25 0 0 1-12.5 0C5.75 10.1 12 3.5 12 3.5z'],
  temperature: ['M10 13.5V5a2 2 0 1 1 4 0v8.5a4 4 0 1 1-4 0z', 'M12 9v6.5'],
  pen: ['M4 20l1-4.5L15.5 5a2.1 2.1 0 0 1 3 3L8 18.5z', 'M13.5 7l3 3'],
  highlighter: ['M9 15l-2.5 2.5V20h3l2.5-2.5', 'M9 15l7.5-10.5 4 3L13 17.5z', 'M4 20h16'],
  arrow: ['M5 19 18 6', 'M10 6h8v8'],
  square: ['M5 5h14v14H5z'],
  circle: [C(12, 12, 7.5)],
  text: ['M5 6.5V5h14v1.5', 'M12 5v14', 'M9.5 19h5'],
  blur: ['F:' + C(7, 7, 1.25), 'F:' + C(12, 7, 1.25), 'F:' + C(17, 7, 1.25), 'F:' + C(7, 12, 1.25), 'F:' + C(12, 12, 1.25), 'F:' + C(17, 12, 1.25), 'F:' + C(7, 17, 1.25), 'F:' + C(12, 17, 1.25), 'F:' + C(17, 17, 1.25)],
  eraser: ['M8.5 19.5h11', 'M4.6 14.6l9.5-9.5a2 2 0 0 1 2.8 0l2 2a2 2 0 0 1 0 2.8l-9.4 9.6H8.6z', 'M9.5 9.5l5 5'],
} as const;
export type IconName = keyof typeof ICONS;

export const Icon = ({ name, size }: { name: IconName; size?: number }) => (
  <svg className="gz-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.75} strokeLinecap="round" strokeLinejoin="round" aria-hidden
    style={size ? { width: size, height: size } : undefined}>
    {ICONS[name].map((d, i) => (d.startsWith('F:') ? <path key={i} d={d.slice(2)} fill="currentColor" stroke="none" /> : <path key={i} d={d} />))}
  </svg>
);

export function IconButton({ icon, label, active, className, ...rest }: React.ButtonHTMLAttributes<HTMLButtonElement> & { icon: IconName; label: string; active?: boolean }) {
  return (
    <button {...rest} type="button" className={cx('gz-iconbtn', className)} aria-label={label} title={label} aria-pressed={active}><Icon name={icon} /></button>
  );
}

export function Button({ variant = 'quiet', icon, children, className, ...rest }: React.ButtonHTMLAttributes<HTMLButtonElement> & { variant?: 'primary' | 'quiet' | 'ghost' | 'danger'; icon?: IconName }) {
  return <button type="button" {...rest} className={cx('gz-btn', 'gz-btn-' + variant, className)}>{icon && <Icon name={icon} />}{children}</button>;
}

export function Pick<T extends string>({ label, value, options, onChange }: { label: string; value: T; options: Record<T, string>; onChange: (v: T) => void }) {
  return (
    <label className="hz-pick"><span>{label}</span>
      <select value={value} onChange={(e) => onChange(e.target.value as T)}>
        {(Object.keys(options) as T[]).map((k) => <option key={k} value={k}>{options[k]}</option>)}
      </select>
    </label>
  );
}

/** How many open questions switch an element off. The mark is ours, so what the page switches off itself stays off. */
const offs = new WeakMap<Element, number>();
const OURS = 'over';
/** Where the keyboard was before each thing that's open, the nearest first. */
const befores = new WeakMap<Element, Element[]>();

/** For what lies over the page: the keyboard comes in and stays in, a screen reader hears nothing of what's behind,
 *  and afterwards the keyboard is back where it was. */
export function useOver(ref: React.RefObject<HTMLElement>, on = true) {
  const [from] = useState<Element[]>(() => {
    const a = document.activeElement;
    if (!a || a === document.body) return [];
    const under = a.closest('.hz-cover,.hz-viewer');
    return [a, ...((under && befores.get(under)) ?? [])];
  });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!on || !el) return;
    befores.set(el, from);
    const behind: Element[] = [];
    for (let at: Element = el; at !== document.body && at.parentElement; at = at.parentElement)
      for (const x of at.parentElement.children) {
        // What's announced has to stay to be heard.
        if (x === at || x.matches('script,style,[role=status],[role=alert]') || (x.hasAttribute('inert') && x.getAttribute('inert') !== OURS)) continue;
        offs.set(x, (offs.get(x) ?? 0) + 1); x.setAttribute('inert', OURS); behind.push(x);
      }
    if (!el.contains(document.activeElement)) (el.querySelector<HTMLElement>('[role=dialog]') ?? el).focus({ preventScroll: true });
    return () => {
      for (const x of behind) { const n = (offs.get(x) ?? 1) - 1; offs.set(x, n); if (!n && x.getAttribute('inert') === OURS) x.removeAttribute('inert'); }
      queueMicrotask(() => {
        if (document.activeElement && document.activeElement !== document.body) return;
        const to = from.find((x) => x.isConnected && !x.closest('[inert]'));
        // Among the cards it goes to the one you're on now: in the viewer you may have gone on to another.
        (to?.matches('.hz-card,.hz-line') ? document.querySelector<HTMLElement>('.hz-card.hz-focus,.hz-line.hz-focus') : to as HTMLElement | undefined)?.focus({ preventScroll: true });
      });
    };
  }, [on]);
}

export type MenuItem = { icon: IconName; label: string; keys?: string; run: () => void } | '-';
export function Menu({ x, y, items, onDone }: { x: number; y: number; items: MenuItem[]; onDone: () => void }) {
  const ref = useRef<HTMLDivElement>(null), cover = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState({ left: x, top: y });
  useLayoutEffect(() => {
    const b = ref.current!.getBoundingClientRect();
    setAt({ left: Math.max(8, Math.min(x, innerWidth - b.width - 8)), top: Math.max(8, Math.min(y, innerHeight - b.height - 8)) });
    ref.current!.querySelector('button')?.focus();
  }, [x, y]);
  useOver(cover);
  const move = (e: React.KeyboardEvent) => {
    e.stopPropagation();
    if (e.key === 'Escape') return onDone();
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const all = [...ref.current!.querySelectorAll('button')];
    all[(all.indexOf(document.activeElement as HTMLButtonElement) + (e.key === 'ArrowDown' ? 1 : -1) + all.length) % all.length].focus();
  };
  return (
    <div ref={cover} className="hz-cover" onMouseDown={(e) => { if (e.target === e.currentTarget) onDone(); }} onContextMenu={(e) => { e.preventDefault(); onDone(); }}>
      <div ref={ref} className="gz-menu hz-menu" role="menu" style={at} onKeyDown={move}>
        {items.map((it, i) => it === '-' ? <div key={i} className="gz-menu-sep" /> : (
          <button key={i} type="button" role="menuitem" className="gz-menu-item" onClick={() => { onDone(); it.run(); }}>
            <Icon name={it.icon} /><span className="gz-menu-item-label">{it.label}</span>{it.keys && <kbd className="gz-kbd">{keys(it.keys)}</kbd>}
          </button>
        ))}
      </div>
    </div>
  );
}

export function Dialog({ title, children, onClose }: { title: string; children: React.ReactNode; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  useOver(ref);
  return (
    <div ref={ref} className="hz-cover hz-scrim" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }} onKeyDown={(e) => { e.stopPropagation(); if (e.key === 'Escape') onClose(); }}>
      <div className="hz-dialog" tabIndex={-1} role="dialog" aria-modal="true" aria-label={title}><div className="gz-panel-title">{title}</div>{children}</div>
    </div>
  );
}

/** A number that ticks over like an old counter. */
export function Ticker({ n }: { n: number }) {
  const was = useRef(n), by = Math.sign(n - was.current);
  useLayoutEffect(() => { was.current = n; });
  return <b className="hz-ticker"><span key={n} className={cx(by > 0 && 'up', by < 0 && 'down')}>{n.toLocaleString(lang)}</span></b>;
}

/** State that is remembered between runs. */
export function useSaved<T>(key: string, initial: T) {
  const [v, set] = useState<T>(() => { try { return JSON.parse(localStorage.getItem('hizou.' + key) ?? '') as T; } catch { return initial; } });
  return [v, (n: T) => { localStorage.setItem('hizou.' + key, JSON.stringify(n)); set(n); }] as const;
}
