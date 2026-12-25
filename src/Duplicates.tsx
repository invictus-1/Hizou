// Duplicates: the same picture or video more than once, side by side, with the best one picked out.
import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { bytes, clock, coverUrl, dateTime, label, many, type Library, type Row } from './model';
import type { Say } from './Panels';
import { Button, cx, Dialog, Icon } from './ui';
import { sentences, tr, trn } from './words';

type Found = { at: number | null; pairs: Array<[number, number, boolean]> };
type Group = { key: string; rows: Row[]; near: boolean; exact: boolean };
type Done = { done: number; failed: number };

/** The best first: the most detail, then the biggest file, then the one you've had longest. */
const best = (rows: Row[]) => [...rows].sort((a, b) => b.w * b.h - a.w * a.h || b.size - a.size || a.created - b.created || a.id - b.id);

function groups(lib: Library, pairs: Found['pairs'], near: boolean): Group[] {
  const files = new Map<number, Row[]>(), up = new Map<number, number>(), loose = new Set<number>();
  for (const r of lib.rows) if (!r.missing) (files.get(r.item) ?? files.set(r.item, []).get(r.item)!).push(r);
  const top = (i: number): number => { let t = i; while (up.has(t)) t = up.get(t)!; if (t !== i) up.set(i, t); return t; };
  for (const [a, b, n] of pairs) {
    if ((n && !near) || !files.has(a) || !files.has(b)) continue;
    const x = top(a), y = top(b);
    if (x !== y) up.set(y, x);
    if (n) loose.add(a);
  }
  const all = new Map<number, Row[]>();
  for (const [item, rows] of files) if (rows.length > 1 || up.has(item)) { const t = top(item); (all.get(t) ?? all.set(t, []).get(t)!).push(...rows); }
  // The one everything was joined to has no link of its own.
  for (const [t, rows] of all) if (!rows.some((r) => r.item === t)) rows.push(...(files.get(t) ?? []));
  return [...all.values()].filter((rows) => rows.length > 1).map((rows) => {
    const list = best(rows);
    return { key: list.map((r) => r.id).join(), rows: list, near: rows.some((r) => loose.has(r.item)), exact: rows.every((r) => r.size === rows[0].size && r.w === rows[0].w) };
  }).sort((a, b) => spare(b) - spare(a));
}
const spare = (g: Group) => g.rows.slice(1).reduce((n, r) => n + r.size, 0);

function Card({ g, lib, busy, act, not, compare, open }: { g: Group; lib: Library; busy: boolean; act: (g: Group, keep: Row[]) => void; not: (g: Group) => void; compare: (r: Row[]) => void; open: (r: Row) => void }) {
  const [keep, setKeep] = useState(() => new Set([g.rows[0].id]));
  const kept = g.rows.filter((r) => keep.has(r.id)), gone = g.rows.length - kept.length;
  const most = Math.max(...g.rows.map((r) => r.w * r.h)), big = Math.max(...g.rows.map((r) => r.size));
  const toggle = (id: number) => { const n = new Set(keep); if (!n.delete(id)) n.add(id); if (n.size) setKeep(n); };
  return (
    <article className="hz-dupe">
      <div className="hz-dupe-row">{g.rows.map((r) => {
        const src = coverUrl(lib, r), on = keep.has(r.id);
        return (
          <div key={r.id} className={cx('hz-dupe-one', on && 'on')}>
            <button type="button" aria-pressed={on} title={on ? tr('Keeping this one') : tr('Click to keep this one too')} onClick={() => toggle(r.id)} onDoubleClick={() => open(r)}>
              {src ? <img src={src} alt="" loading="lazy" draggable={false} /> : <Icon name={r.video ? 'film' : 'image'} size={32} />}
              <em>{on ? <><Icon name="check" size={14} />{tr('Keep')}</> : <><Icon name="trash" size={14} />{tr('Delete')}</>}</em></button>
            <b title={r.name}>{label(r)}</b>
            <p><span className={cx(r.w * r.h === most && g.rows.some((x) => x.w * x.h < most) && 'best')}>{r.w ? `${r.w} × ${r.h}` : ''}</span><span className={cx(r.size === big && g.rows.some((x) => x.size < big) && 'best')}>{bytes(r.size)}</span><span>{r.name.split('.').pop()?.toUpperCase()}</span>{r.video && <span>{clock(r.dur)}</span>}</p>
            <p title={lib.folders.get(r.folder)?.path}>{lib.folders.get(r.folder)?.path}</p>
            <p>{[dateTime(r.modified), r.fav && tr('Favorite'), r.plays > 0 && many(r.plays, 'play'), r.o > 0 && `O ${r.o}`].filter(Boolean).join(' · ')}</p>
          </div>);
      })}</div>
      <div className="hz-row">
        <Button variant="primary" disabled={busy || !gone} onClick={() => act(g, kept)}>{tr('Keep {kept}, delete {gone}', { kept: kept.length, gone })}</Button>
        {g.rows.length < 5 && g.rows.every((r) => !r.video) && <Button icon="columns" onClick={() => compare(g.rows)}>{tr('Compare')}</Button>}
        {new Set(g.rows.map((r) => r.item)).size > 1 && <Button variant="ghost" disabled={busy} onClick={() => not(g)}>{tr('Not duplicates')}</Button>}
        <span className="hz-dupe-kind">{g.exact ? tr('Look like exact copies') : g.near ? tr('Nearly the same') : tr('Same, saved differently')}</span>
      </div>
    </article>
  );
}

export function Duplicates({ lib, busy, after, compare, open, say }: { lib: Library; busy: boolean; after: () => void; compare: (r: Row[]) => void; open: (r: Row) => void; say: Say }) {
  const [found, setFound] = useState<Found | null>(null);
  const [near, setNear] = useState(false);
  const [working, setWorking] = useState(false);
  const [asking, setAsking] = useState(false);
  const [shown, setShown] = useState(40);
  const load = useCallback(() => invoke<Found>('duplicates').then(setFound, say), []);
  useEffect(() => { load(); }, [lib.locked]);
  const all = useMemo(() => (found ? groups(lib, found.pairs, near) : []), [lib, found, near]);
  const exact = useMemo(() => all.filter((g) => g.exact), [all]);
  const look = () => invoke<number>('find_duplicates').then(load, say).finally(() => invoke('make_media').catch(() => {}));
  const run = async (list: Array<{ keep: number; drop: number[] }>, careful: boolean) => {
    setWorking(true);
    try {
      const d = await invoke<Done>('keep_one', { groups: list, exact: careful });
      say(sentences(trn('Put {n} files in the Recycle Bin. Their plays and favorites are with the one you kept.', d.done), d.failed > 0 && trn('{n} files left alone.', d.failed)));
      after();
    } catch (e) { say(e); }
    setWorking(false);
  };
  return (
    <div className="hz-doc hz-dupes">
      <section className="hz-tagger"><div><h2>{!found ? tr('Duplicates') : found.at ? (all.length ? trn('{n} sets of duplicates', all.length) : tr('No duplicates')) : tr('Find duplicates')}</h2>
        <p>{found?.at ? sentences(all.length > 0 && tr('Deleting the extra ones frees {size}.', { size: bytes(all.reduce((n, g) => n + spare(g), 0)) }), tr('Last looked {when}.', { when: dateTime(found.at) })) : tr('Finds the same picture or video saved more than once, even in another size, quality or format. The first time takes a while; after that only new files are looked at.')}</p></div>
        {exact.length > 0 && <Button disabled={busy || working} onClick={() => setAsking(true)}>{working ? tr('Deleting…') : tr('Delete all exact copies')}</Button>}
        <Button variant="primary" disabled={busy || working} onClick={look}>{busy ? tr('Looking…') : found?.at ? tr('Look again') : tr('Find duplicates')}</Button></section>
      {!!found?.at && <label className="hz-check hz-flush"><input type="checkbox" checked={near} onChange={(e) => setNear(e.target.checked)} />{tr('Also show nearly the same: versions of a picture with small changes')}</label>}
      {all.slice(0, shown).map((g) => <Card key={g.key} {...{ g, lib, compare, open }} busy={working}
        act={(g, keep) => run([{ keep: keep[0].id, drop: g.rows.filter((r) => !keep.includes(r)).map((r) => r.id) }], false)}
        not={(g) => invoke('not_duplicates', { items: [...new Set(g.rows.map((r) => r.item))] }).then(load, say)} />)}
      {all.length > shown && <Button onClick={() => setShown(shown + 40)}>{tr('Show more')}</Button>}
      {asking && <Dialog title={tr('Delete all exact copies?')} onClose={() => setAsking(false)}><form onSubmit={(e) => { e.preventDefault(); setAsking(false); run(exact.map((g) => ({ keep: g.rows[0].id, drop: g.rows.slice(1).map((r) => r.id) })), true); }}>
        <p>{trn('Up to {n} files ({size}) go to the Recycle Bin. One of each stays, with all the plays and favorites. Each copy is checked byte by byte first, so this can take a while.', exact.reduce((n, g) => n + g.rows.length - 1, 0), { size: bytes(exact.reduce((n, g) => n + spare(g), 0)) })}</p>
        <div className="hz-row"><Button variant="danger" type="submit">{tr('Delete')}</Button><Button autoFocus onClick={() => setAsking(false)}>{tr('Keep')}</Button></div></form></Dialog>}
    </div>
  );
}
