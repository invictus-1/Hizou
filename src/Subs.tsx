import React, { useRef, useState } from 'react';
import type { Folder, Library } from './model';
import { Button, cx, useOver } from './ui';
import { tr } from './words';

/** Folders that don't show in the ones above them. Opened themselves, they do. */
export type Out = Set<number>;

/** How many of the folders under this one are left out. What's in one that is doesn't count again. */
export const left = (f: Folder, out: Out): number => f.kids.reduce((n, k) => n + (out.has(k.id) ? 1 : left(k, out)), 0);

/** Which subfolders a folder shows the files of. */
export function Subs({ lib, folder, out, setOut }: { lib: Library; folder: Folder; out: Out; setOut: (o: Out) => void }) {
  const [at, setAt] = useState<{ x: number; y: number } | null>(null), n = left(folder, out);
  if (!folder.kids.length) return null;
  return <>
    <Button variant="ghost" className={cx(n > 0 && 'hz-hot')} aria-haspopup="dialog" aria-expanded={!!at} onClick={(e) => { const b = e.currentTarget.getBoundingClientRect(); setAt({ x: b.left, y: b.bottom + 4 }); }}>{n ? tr('Left out: {n}', { n }) : tr('Leave some out')}</Button>
    {at && <Ticks {...{ lib, folder, out, setOut, at }} onDone={() => setAt(null)} />}
  </>;
}

/** All of them, each with a tick. `title`: a sheet on the phone says it already. */
export function Which({ lib, folder, out, setOut, title = true }: { lib: Library; folder: Folder; out: Out; setOut: (o: Out) => void; title?: boolean }) {
  const turn = (ids: number[], on: boolean) => {
    const o = new Set(out);
    ids.forEach((id) => (on ? o.delete(id) : o.add(id)));
    setOut(lib.locked ? o : new Set([...o].filter((id) => lib.folders.has(id))) /* ones that are gone by now */);
  };
  const under = (f: Folder): number[] => f.kids.flatMap((k) => [k.id, ...under(k)]);
  const rows = (f: Folder, depth: number, gone: boolean): React.ReactNode[] => f.kids.flatMap((k) => {
    const off = gone || out.has(k.id);
    return [<label key={k.id} className="hz-check" style={{ paddingLeft: 8 + depth * 20 }}><input type="checkbox" checked={!off} disabled={gone} onChange={(e) => turn([k.id], e.target.checked)} /><span>{k.name}</span></label>, ...rows(k, depth + 1, off)];
  });
  return <>
    <div className="hz-subs-top">{title && <b>{tr('Subfolders that show here')}</b>}<Button variant="ghost" onClick={() => turn(under(folder), true)}>{tr('All')}</Button><Button variant="ghost" onClick={() => turn(folder.kids.map((k) => k.id), false)}>{tr('None')}</Button></div>
    <div className="hz-subs-list">{rows(folder, 0, false)}</div>
  </>;
}

function Ticks({ at, onDone, ...which }: { lib: Library; folder: Folder; out: Out; setOut: (o: Out) => void; at: { x: number; y: number }; onDone: () => void }) {
  const cover = useRef<HTMLDivElement>(null);
  useOver(cover);
  return (
    <div ref={cover} className="hz-cover" onMouseDown={(e) => { if (e.target === e.currentTarget) onDone(); }} onKeyDown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); onDone(); } }}>
      <div className="gz-menu hz-menu hz-subs" role="dialog" tabIndex={-1} aria-label={tr('Subfolders that show here')} style={{ left: Math.max(8, Math.min(at.x, innerWidth - 328)), top: at.y, maxHeight: `calc(100vh - ${at.y + 8}px)` }}>
        <Which {...which} />
      </div>
    </div>
  );
}
