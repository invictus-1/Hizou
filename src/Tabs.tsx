// The videos open in tabs, along the top of the library. They work like a browser's: drag one to move it, press the
// wheel to close it, right-click for more. The player draws the same strip itself (player/player.lua).
import { invoke } from '@tauri-apps/api/core';
import React, { useRef, useState } from 'react';
import { coverUrl, label, type Library, type Row } from './model';
import { cx, Icon, IconButton, Button, Menu, type MenuItem } from './ui';
import { tr } from './words';

export type Tab = { id: number; file: number; on: boolean };
export type OpenTab = Tab & { row: Row };

/** `list` with the thing at `from` moved to `to`. */
export const moved = <T,>(list: T[], from: number, to: number): T[] => { const l = [...list]; l.splice(to, 0, ...l.splice(from, 1)); return l; };

export function TabStrip({ lib, tabs, show, move, say }: { lib: Library; tabs: OpenTab[]; show: (t: Tab) => void; /** Where it goes, shown before the player says so. */ move: (id: number, to: number) => void; say: (t: unknown) => void }) {
  const row = useRef<HTMLDivElement>(null);
  const held = useRef<{ i: number; x: number; scroll: number; far: boolean; mids: number[]; step: number } | null>(null);
  const [drag, setDrag] = useState<{ i: number; dx: number; to: number } | null>(null);
  /** The click that ends a drag isn't a click. */
  const dragged = useRef(0);
  const [menu, setMenu] = useState<{ id: number; x: number; y: number } | null>(null);
  const close = (id: number | null) => invoke('tab_close', { id }).catch(say);

  const down = (e: React.PointerEvent, i: number) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest('.gz-iconbtn')) return;
    const all = [...row.current!.children].map((c) => c.getBoundingClientRect());
    held.current = { i, x: e.clientX, scroll: row.current!.scrollLeft, far: false, mids: all.map((r) => r.left + r.width / 2), step: all.length > 1 ? all[1].left - all[0].left : 0 };
  };
  const go = (e: React.PointerEvent) => {
    const h = held.current;
    if (!h) return;
    if (!(e.buttons & 1)) { held.current = null; setDrag(null); return; }
    const dx = e.clientX - h.x + row.current!.scrollLeft - h.scroll;
    if (!h.far) { if (Math.abs(dx) < 6 || tabs.length < 2) return; h.far = true; e.currentTarget.setPointerCapture(e.pointerId); }
    const mid = h.mids[h.i] + dx;
    let to = h.i;
    while (to < h.mids.length - 1 && mid > h.mids[to + 1]) to++;
    while (to > 0 && mid < h.mids[to - 1]) to--;
    const least = h.mids[0] - h.mids[h.i], most = h.mids[h.mids.length - 1] - h.mids[h.i];
    setDrag({ i: h.i, dx: Math.max(least, Math.min(most, dx)), to });
  };
  const up = (e: React.PointerEvent) => {
    const h = held.current;
    held.current = null; setDrag(null);
    if (!h?.far) return;
    dragged.current = performance.now();
    if (drag && drag.to !== h.i && e.type === 'pointerup') move(tabs[h.i].id, drag.to);
  };
  /** How far a tab steps aside for the one that's dragged. */
  const aside = (i: number) => (!drag ? 0 : i === drag.i ? drag.dx : i > drag.i && i <= drag.to ? -1 : i < drag.i && i >= drag.to ? 1 : 0);

  const items = (id: number): MenuItem[] => {
    const i = tabs.findIndex((t) => t.id === id), t = tabs[i];
    if (!t) return [];
    return [
      { icon: 'play', label: tr('Go to it'), run: () => show(t) },
      { icon: 'close', label: tr('Close'), keys: 'Middle-click', run: () => close(id) },
      ...(tabs.length > 1 ? [{ icon: 'close', label: tr('Close the others'), run: () => invoke('tab_close_beside', { id, after: false }).catch(say) }] as MenuItem[] : []),
      ...(i < tabs.length - 1 ? [{ icon: 'close', label: tr('Close those to the right'), run: () => invoke('tab_close_beside', { id, after: true }).catch(say) }] as MenuItem[] : []),
      '-',
      ...(i > 0 ? [{ icon: 'back', label: tr('Move to the start'), run: () => move(id, 0) }] as MenuItem[] : []),
      { icon: 'undo', label: tr('Open the last closed again'), keys: 'Ctrl+Shift+T', run: () => reopen(say) },
    ];
  };
  return (
    <div className="hz-tabs" role="toolbar" aria-label={tr('Videos open in tabs')}>
      <span className="hz-tab-lib" aria-current="page"><Icon name="grid" size={14} />{tr('Library')}</span>
      <div ref={row} className={cx('hz-tabs-row', drag && 'dragging')} onWheel={(e) => { row.current!.scrollLeft += e.deltaY || e.deltaX; }}>
        {tabs.map((t, i) => { const src = coverUrl(lib, t.row), by = aside(i); return (
          <div key={t.id} className={cx('hz-tab', t.on && 'on', drag?.i === i && 'held')} style={by ? { transform: `translateX(${drag?.i === i ? by + 'px' : `calc(${by} * ${held.current?.step ?? 0}px)`})` } : undefined}
            onPointerDown={(e) => down(e, i)} onPointerMove={go} onPointerUp={up} onPointerCancel={up}
            onMouseDown={(e) => { if (e.button === 1) e.preventDefault(); }} onAuxClick={(e) => { if (e.button === 1) close(t.id); }}
            onContextMenu={(e) => { e.preventDefault(); setMenu({ id: t.id, x: e.clientX, y: e.clientY }); }}>
            <button type="button" className="hz-tab-main" title={tr('Play {name}', { name: label(t.row) })} onClick={() => { if (performance.now() - dragged.current > 80) show(t); }}>{src ? <img src={src} alt="" draggable={false} /> : <Icon name="film" size={14} />}<span>{label(t.row)}</span></button>
            <IconButton icon="close" label={tr('Close {name}', { name: label(t.row) })} onClick={() => close(t.id)} /></div>); })}</div>
      {tabs.length > 1 && <Button variant="ghost" onClick={() => close(null)}>{tr('Close all')}</Button>}
      {menu && <Menu x={menu.x} y={menu.y} items={items(menu.id)} onDone={() => setMenu(null)} />}
    </div>
  );
}

const NAMES: Record<string, string> = { ' ': 'SPACE', '#': 'SHARP', ArrowLeft: 'LEFT', ArrowRight: 'RIGHT', ArrowUp: 'UP', ArrowDown: 'DOWN', Escape: 'ESC', Backspace: 'BS', PageDown: 'PGDWN', PageUp: 'PGUP', Delete: 'DEL', Insert: 'INS', MediaPlayPause: 'PLAYPAUSE', MediaTrackNext: 'NEXT', MediaTrackPrevious: 'PREV' };
/** What the player calls a key, or nothing if it's only Ctrl, Shift or Alt by itself. */
export function playerKey(e: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'altKey' | 'shiftKey'>): string | null {
  if (['Control', 'Shift', 'Alt', 'AltGraph', 'Meta', 'CapsLock', 'Dead', 'Process', 'Unidentified'].includes(e.key)) return null;
  const one = [...e.key].length === 1 && e.key !== ' ';
  // A letter carries its Shift in itself.
  return `${e.ctrlKey ? 'Ctrl+' : ''}${e.altKey ? 'Alt+' : ''}${e.shiftKey && !one ? 'Shift+' : ''}${NAMES[e.key] ?? (one ? e.key : e.key.toUpperCase())}`;
}

/** The tab that was closed last, again. */
export const reopen = (say: (t: unknown) => void) => invoke<boolean>('tab_reopen').then((was) => { if (!was) say(tr("There's no closed tab to open again.")); }, say);
